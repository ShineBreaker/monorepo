//! 桌面通知栏图标（StatusNotifierItem）与右键菜单（com.canonical.dbusmenu）。
//!
//! 守护进程主循环为纯 Tokio（零 GTK4），托盘 D-Bus 服务运行在极轻量的独立 `glib::MainContext`
//! 线程中，菜单点击与激活事件经 `mpsc` 通道送回守护进程主循环。

use bot_glance_core::i18n;
use gio::prelude::*;
use glib::variant::ObjectPath;
use glib::{Variant, VariantDict, VariantTy};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::mpsc;

const SNI_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/MenuBar";
const MENU_REVISION: u32 = 2;
// 已发布的动作 ID 不随显示顺序变化；4 是退出前的分隔线。
const MENU_ORDER: [i32; 9] = [1, 2, 9, 7, 6, 8, 3, 4, 5];
const WATCHER_NAME: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";

const SNI_XML: &str = r#"<node>
  <interface name="org.kde.StatusNotifierItem">
    <property name="Category" type="s" access="read"/>
    <property name="Id" type="s" access="read"/>
    <property name="Title" type="s" access="read"/>
    <property name="Status" type="s" access="read"/>
    <property name="WindowId" type="u" access="read"/>
    <property name="IconThemePath" type="s" access="read"/>
    <property name="IconName" type="s" access="read"/>
    <property name="IconPixmap" type="a(iiay)" access="read"/>
    <property name="OverlayIconName" type="s" access="read"/>
    <property name="OverlayIconPixmap" type="a(iiay)" access="read"/>
    <property name="AttentionIconName" type="s" access="read"/>
    <property name="AttentionIconPixmap" type="a(iiay)" access="read"/>
    <property name="AttentionMovieName" type="s" access="read"/>
    <property name="ToolTip" type="(sa(iiay)ss)" access="read"/>
    <property name="Menu" type="o" access="read"/>
    <property name="ItemIsMenu" type="b" access="read"/>
    <method name="ContextMenu">
      <arg name="x" type="i" direction="in"/>
      <arg name="y" type="i" direction="in"/>
    </method>
    <method name="Activate">
      <arg name="x" type="i" direction="in"/>
      <arg name="y" type="i" direction="in"/>
    </method>
    <method name="SecondaryActivate">
      <arg name="x" type="i" direction="in"/>
      <arg name="y" type="i" direction="in"/>
    </method>
    <method name="Scroll">
      <arg name="delta" type="i" direction="in"/>
      <arg name="orientation" type="s" direction="in"/>
    </method>
    <signal name="NewTitle"/>
    <signal name="NewIcon"/>
    <signal name="NewAttentionIcon"/>
    <signal name="NewOverlayIcon"/>
    <signal name="NewToolTip"/>
    <signal name="NewStatus">
      <arg name="status" type="s"/>
    </signal>
  </interface>
</node>"#;

const MENU_XML: &str = r#"<node>
  <interface name="com.canonical.dbusmenu">
    <property name="Version" type="u" access="read"/>
    <property name="TextDirection" type="s" access="read"/>
    <property name="Status" type="s" access="read"/>
    <property name="IconThemePath" type="as" access="read"/>
    <method name="GetLayout">
      <arg name="parentId" type="i" direction="in"/>
      <arg name="recursionDepth" type="i" direction="in"/>
      <arg name="propertyNames" type="as" direction="in"/>
      <arg name="revision" type="u" direction="out"/>
      <arg name="layout" type="(ia{sv}av)" direction="out"/>
    </method>
    <method name="GetGroupProperties">
      <arg name="ids" type="ai" direction="in"/>
      <arg name="propertyNames" type="as" direction="in"/>
      <arg name="properties" type="a(ia{sv})" direction="out"/>
    </method>
    <method name="GetProperty">
      <arg name="id" type="i" direction="in"/>
      <arg name="name" type="s" direction="in"/>
      <arg name="value" type="v" direction="out"/>
    </method>
    <method name="Event">
      <arg name="id" type="i" direction="in"/>
      <arg name="eventId" type="s" direction="in"/>
      <arg name="data" type="v" direction="in"/>
      <arg name="timestamp" type="u" direction="in"/>
    </method>
    <method name="AboutToShow">
      <arg name="id" type="i" direction="in"/>
      <arg name="needUpdate" type="b" direction="out"/>
    </method>
    <method name="AboutToShowGroup">
      <arg name="ids" type="ai" direction="in"/>
      <arg name="updatesNeeded" type="ai" direction="out"/>
      <arg name="idErrors" type="ai" direction="out"/>
    </method>
    <signal name="ItemsPropertiesUpdated">
      <arg name="updatedProps" type="a(ia{sv})"/>
      <arg name="removedProps" type="a(ias)"/>
    </signal>
    <signal name="LayoutUpdated">
      <arg name="revision" type="u"/>
      <arg name="parent" type="i"/>
    </signal>
    <signal name="ItemActivationRequested">
      <arg name="id" type="i"/>
      <arg name="timestamp" type="u"/>
    </signal>
  </interface>
</node>"#;

/// 托盘发回守护进程主循环的动作。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrayAction {
    OpenMain,
    QuickPrompt,
    Settings,
    ResetPosition,
    ReloadConfig,
    BigBang,
    Reconnect,
    Quit,
}

/// 菜单动作与主循环之间的回调。
pub struct Hooks {
    open_main_visible: Rc<dyn Fn() -> bool>,
    dispatch: Rc<dyn Fn(TrayAction)>,
}

/// 后台独立线程托管的托盘句柄；`Drop` 时有序退出 `glib::MainLoop`。
pub struct TrayHandle {
    context: Option<glib::MainContext>,
    quit_flag: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

// 进程只有一个 SNI，只有托盘真正接收了注册才把管理动作从默认桌宠菜单移走。
static REGISTERED: AtomicBool = AtomicBool::new(false);

pub(crate) fn is_registered() -> bool {
    REGISTERED.load(Ordering::Acquire)
}

impl TrayHandle {
    pub fn spawn(
        tx: mpsc::UnboundedSender<TrayAction>,
        open_main_visible: Arc<AtomicBool>,
    ) -> Self {
        let quit_flag = Arc::new(AtomicBool::new(false));
        let (ctx_tx, ctx_rx) = std::sync::mpsc::sync_channel::<Option<glib::MainContext>>(1);
        let thread_quit = Arc::clone(&quit_flag);
        let thread = std::thread::Builder::new()
            .name("bot-glance-tray".to_owned())
            .stack_size(256 * 1024)
            .spawn(move || {
                let ctx = glib::MainContext::new();
                let Ok(_guard) = ctx.acquire() else {
                    let _ = ctx_tx.send(None);
                    return;
                };
                let _ = ctx.with_thread_default(|| {
                    let hooks = Hooks {
                        open_main_visible: Rc::new(move || {
                            open_main_visible.load(Ordering::Acquire)
                        }),
                        dispatch: Rc::new(move |action| {
                            if tx.send(action).is_err() {
                                log::debug!("tray: daemon stopped");
                            }
                        }),
                    };
                    let Some(tray) = Tray::install(hooks) else {
                        let _ = ctx_tx.send(None);
                        return;
                    };
                    let name = tray.bus_name().to_owned();
                    let watch = gio::bus_watch_name_on_connection(
                        &tray.connection,
                        WATCHER_NAME,
                        gio::BusNameWatcherFlags::NONE,
                        move |connection, _, _| {
                            REGISTERED.store(
                                register_with_watcher(&connection, &name),
                                Ordering::Release,
                            );
                        },
                        |_, _| REGISTERED.store(false, Ordering::Release),
                    );
                    let _ = ctx_tx.send(Some(ctx.clone()));
                    while !thread_quit.load(Ordering::Acquire) {
                        ctx.iteration(true);
                    }
                    gio::bus_unwatch_name(watch);
                    REGISTERED.store(false, Ordering::Release);
                });
            })
            .ok();
        let context = ctx_rx.recv().ok().flatten();
        Self {
            context,
            quit_flag,
            thread,
        }
    }
}

impl Drop for TrayHandle {
    fn drop(&mut self) {
        self.quit_flag.store(true, Ordering::Release);
        if let Some(ctx) = &self.context {
            ctx.wakeup();
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

/// 已注册到会话总线上的托盘图标；存活期间持有连接与对象注册。
pub struct Tray {
    connection: gio::DBusConnection,
    bus_name: String,
    _sni: gio::RegistrationId,
    _menu: gio::RegistrationId,
}

impl Tray {
    /// 尝试在会话总线上建立托盘图标；没有会话总线或没有 watcher 时只记日志，不影响程序运行。
    pub fn install(hooks: Hooks) -> Option<Self> {
        let connection = match gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>) {
            Ok(connection) => connection,
            Err(error) => {
                log::debug!("tray: no session bus: {error}");
                return None;
            }
        };
        let bus_name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
        match own_name(&connection, &bus_name) {
            Ok(true) => {}
            Ok(false) => {
                log::warn!("tray: session bus refused name {bus_name}");
                return None;
            }
            Err(error) => {
                log::warn!("tray: cannot own {bus_name}: {error}");
                return None;
            }
        }

        let sni_node = gio::DBusNodeInfo::for_xml(SNI_XML).ok()?;
        let menu_node = gio::DBusNodeInfo::for_xml(MENU_XML).ok()?;
        let sni_iface = sni_node.lookup_interface("org.kde.StatusNotifierItem")?;
        let menu_iface = menu_node.lookup_interface("com.canonical.dbusmenu")?;
        let hooks = Rc::new(hooks);

        let sni = connection
            .register_object(SNI_PATH, &sni_iface)
            .method_call({
                let hooks = Rc::clone(&hooks);
                move |_conn, _sender, _path, _iface, method, _params, invocation| match method {
                    "Activate" | "SecondaryActivate" => {
                        log::debug!("tray: activate");
                        (hooks.dispatch)(TrayAction::OpenMain);
                        invocation.return_value(None);
                    }
                    "ContextMenu" | "Scroll" => invocation.return_value(None),
                    other => invocation.return_dbus_error(
                        "org.freedesktop.DBus.Error.UnknownMethod",
                        &format!("unknown StatusNotifierItem method {other}"),
                    ),
                }
            })
            .property(|_conn, _sender, _path, _iface, property| sni_property(property))
            .build()
            .map_err(|error| log::warn!("tray: cannot export StatusNotifierItem: {error}"))
            .ok()?;

        let menu = connection
            .register_object(MENU_PATH, &menu_iface)
            .method_call({
                let hooks = Rc::clone(&hooks);
                move |_conn, _sender, _path, _iface, method, params, invocation| {
                    menu_method(method, &params, invocation, &hooks);
                }
            })
            .property(|_conn, _sender, _path, _iface, property| menu_property(property))
            .build()
            .map_err(|error| log::warn!("tray: cannot export dbusmenu: {error}"))
            .ok()?;

        Some(Self {
            connection,
            bus_name,
            _sni: sni,
            _menu: menu,
        })
    }

    pub fn bus_name(&self) -> &str {
        &self.bus_name
    }
}

fn own_name(connection: &gio::DBusConnection, name: &str) -> Result<bool, glib::Error> {
    let params = Variant::tuple_from_iter([name.to_variant(), 0u32.to_variant()]);
    let reply = connection.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "RequestName",
        Some(&params),
        None,
        gio::DBusCallFlags::NONE,
        2000,
        None::<&gio::Cancellable>,
    )?;
    let code = reply.child_value(0).get::<u32>().unwrap_or(0);
    Ok(code == 1 || code == 4)
}

fn register_with_watcher(connection: &gio::DBusConnection, bus_name: &str) -> bool {
    let params = Variant::tuple_from_iter([bus_name.to_variant()]);
    match connection.call_sync(
        Some(WATCHER_NAME),
        WATCHER_PATH,
        WATCHER_NAME,
        "RegisterStatusNotifierItem",
        Some(&params),
        None,
        gio::DBusCallFlags::NONE,
        1000,
        None::<&gio::Cancellable>,
    ) {
        Ok(_) => {
            log::info!("tray: icon active as {bus_name}");
            true
        }
        Err(error) => {
            log::debug!("tray: not registered with StatusNotifierWatcher: {error}");
            false
        }
    }
}

fn sni_property(name: &str) -> Variant {
    match name {
        "Category" => "ApplicationStatus".to_variant(),
        "Id" => "bot-glance".to_variant(),
        "Title" => i18n::t("wt.tray.title").to_variant(),
        "Status" => "Active".to_variant(),
        "WindowId" => 0u32.to_variant(),
        "IconThemePath" => "".to_variant(),
        "IconName" => "".to_variant(),
        "IconPixmap" => pixmap_array(),
        "OverlayIconName" | "AttentionIconName" | "AttentionMovieName" => "".to_variant(),
        "OverlayIconPixmap" | "AttentionIconPixmap" => empty_pixmap_array(),
        "ToolTip" => Variant::tuple_from_iter([
            "".to_variant(),
            empty_pixmap_array(),
            i18n::t("wt.tray.title").to_variant(),
            i18n::t("wt.tray.tooltip_description").to_variant(),
        ]),
        "Menu" => ObjectPath::try_from(MENU_PATH.to_owned())
            .map(|path| path.to_variant())
            .unwrap_or_else(|_| MENU_PATH.to_variant()),
        "ItemIsMenu" => false.to_variant(),
        _ => "".to_variant(),
    }
}

fn menu_property(name: &str) -> Variant {
    match name {
        "Version" => 3u32.to_variant(),
        "TextDirection" => "ltr".to_variant(),
        "Status" => "normal".to_variant(),
        "IconThemePath" => Vec::<String>::new().to_variant(),
        _ => "".to_variant(),
    }
}

fn action_for(id: i32) -> Option<TrayAction> {
    match id {
        1 => Some(TrayAction::OpenMain),
        2 => Some(TrayAction::QuickPrompt),
        3 => Some(TrayAction::Reconnect),
        5 => Some(TrayAction::Quit),
        6 => Some(TrayAction::Settings),
        7 => Some(TrayAction::ResetPosition),
        8 => Some(TrayAction::ReloadConfig),
        9 => Some(TrayAction::BigBang),
        _ => None,
    }
}

fn item_pairs(id: i32, hooks: &Hooks) -> Vec<(&'static str, Variant)> {
    match id {
        0 => vec![
            ("children-display", "submenu".to_variant()),
            ("visible", true.to_variant()),
            ("enabled", true.to_variant()),
        ],
        1 => {
            let visible = (hooks.open_main_visible)();
            vec![
                ("label", i18n::t("wt.tray.menu_open_main").to_variant()),
                ("enabled", visible.to_variant()),
                ("visible", visible.to_variant()),
                ("type", "standard".to_variant()),
            ]
        }
        2 => label_pairs(&i18n::t("wt.tray.menu_quick_prompt")),
        3 => label_pairs(&i18n::t("wt.tray.menu_reconnect")),
        4 => vec![
            ("type", "separator".to_variant()),
            ("visible", true.to_variant()),
        ],
        5 => label_pairs(&i18n::t("wt.tray.menu_quit")),
        6 => label_pairs(&i18n::t("wt.tray.menu_settings")),
        7 => label_pairs(&i18n::t("wt.tray.menu_reset_position")),
        8 => label_pairs(&i18n::t("wt.tray.menu_reload")),
        9 => label_pairs(&i18n::t("wt.prompt.big_bang")),
        _ => Vec::new(),
    }
}

fn label_pairs(label: &str) -> Vec<(&'static str, Variant)> {
    vec![
        ("label", label.to_variant()),
        ("enabled", true.to_variant()),
        ("visible", true.to_variant()),
        ("type", "standard".to_variant()),
    ]
}

fn filtered_props(id: i32, filter: &[String], hooks: &Hooks) -> Variant {
    let dict = VariantDict::new(None);
    for (name, value) in item_pairs(id, hooks) {
        if filter.is_empty() || filter.iter().any(|wanted| wanted == name) {
            dict.insert_value(name, &value);
        }
    }
    dict.to_variant()
}

fn layout_variant(id: i32, depth: i32, filter: &[String], hooks: &Hooks) -> Option<Variant> {
    if id != 0 && action_for(id).is_none() && id != 4 {
        return None;
    }
    let props = filtered_props(id, filter, hooks);
    let children: Vec<Variant> = if id == 0 && depth != 0 {
        MENU_ORDER
            .into_iter()
            .filter(|child_id| *child_id != 1 || (hooks.open_main_visible)())
            .filter_map(|child_id| {
                let child_depth = if depth > 0 { depth - 1 } else { depth };
                layout_variant(child_id, child_depth, filter, hooks)
                    .map(|child| Variant::from_variant(&child))
            })
            .collect()
    } else {
        Vec::new()
    };
    let child_array = Variant::array_from_iter::<Variant>(children);
    Some(Variant::tuple_from_iter([
        id.to_variant(),
        props,
        child_array,
    ]))
}

fn menu_method(
    method: &str,
    params: &Variant,
    invocation: gio::DBusMethodInvocation,
    hooks: &Hooks,
) {
    match method {
        "GetLayout" => {
            let Some(parent) = params.child_value(0).get::<i32>() else {
                invocation.return_dbus_error(
                    "org.freedesktop.DBus.Error.InvalidArgs",
                    "parentId must be an int32",
                );
                return;
            };
            let depth = params.child_value(1).get::<i32>().unwrap_or(-1);
            let filter = params
                .child_value(2)
                .get::<Vec<String>>()
                .unwrap_or_default();
            let Some(layout) = layout_variant(parent, depth, &filter, hooks) else {
                invocation.return_dbus_error(
                    "org.freedesktop.DBus.Error.InvalidArgs",
                    "unknown menu parent id",
                );
                return;
            };
            let reply = Variant::tuple_from_iter([MENU_REVISION.to_variant(), layout]);
            invocation.return_value(Some(&reply));
        }
        "GetGroupProperties" => {
            let ids = params.child_value(0).get::<Vec<i32>>().unwrap_or_default();
            let filter = params
                .child_value(1)
                .get::<Vec<String>>()
                .unwrap_or_default();
            let rows: Vec<Variant> = ids
                .into_iter()
                .filter(|id| *id == 0 || action_for(*id).is_some() || *id == 4)
                .map(|id| {
                    Variant::tuple_from_iter([id.to_variant(), filtered_props(id, &filter, hooks)])
                })
                .collect();
            let Ok(element) = VariantTy::new("(ia{sv})") else {
                invocation
                    .return_dbus_error("org.freedesktop.DBus.Error.Failed", "invalid row type");
                return;
            };
            let array = Variant::array_from_iter_with_type(element, rows);
            let reply = Variant::tuple_from_iter([array]);
            invocation.return_value(Some(&reply));
        }
        "GetProperty" => {
            let id = params.child_value(0).get::<i32>().unwrap_or(-1);
            let name = params.child_value(1).get::<String>().unwrap_or_default();
            let known = id == 0 || action_for(id).is_some() || id == 4;
            let pairs = item_pairs(id, hooks);
            let found = pairs.into_iter().find(|(key, _)| *key == name);
            match (known, found) {
                (true, Some((_, value))) => {
                    let wrapped = Variant::from_variant(&value);
                    let reply = Variant::tuple_from_iter([wrapped]);
                    invocation.return_value(Some(&reply));
                }
                _ => invocation.return_dbus_error(
                    "org.freedesktop.DBus.Error.InvalidArgs",
                    "unknown menu item or property",
                ),
            }
        }
        "Event" => {
            let id = params.child_value(0).get::<i32>().unwrap_or(-1);
            let event = params.child_value(1).get::<String>().unwrap_or_default();
            if event == "clicked" {
                dispatch_action(hooks, action_for(id));
            }
            invocation.return_value(None);
        }
        "AboutToShow" => {
            let reply = Variant::tuple_from_iter([false.to_variant()]);
            invocation.return_value(Some(&reply));
        }
        "AboutToShowGroup" => {
            let empty = Vec::<i32>::new().to_variant();
            let reply = Variant::tuple_from_iter([empty.clone(), empty]);
            invocation.return_value(Some(&reply));
        }
        other => invocation.return_dbus_error(
            "org.freedesktop.DBus.Error.UnknownMethod",
            &format!("unknown dbusmenu method {other}"),
        ),
    }
}

fn dispatch_action(hooks: &Hooks, action: Option<TrayAction>) {
    if let Some(action) = action {
        (hooks.dispatch)(action);
    }
}

const TRAY_ICON_32: &[u8] = include_bytes!("../../../assets/tray-32.argb");
const TRAY_ICON_64: &[u8] = include_bytes!("../../../assets/tray-64.argb");

const _: () = assert!(TRAY_ICON_32.len() == 32 * 32 * 4);
const _: () = assert!(TRAY_ICON_64.len() == 64 * 64 * 4);

fn pixmap_array() -> Variant {
    let mut items = Vec::new();
    for (size, data) in [(32i32, TRAY_ICON_32), (64i32, TRAY_ICON_64)] {
        items.push(Variant::tuple_from_iter([
            size.to_variant(),
            size.to_variant(),
            data.to_vec().to_variant(),
        ]));
    }
    match VariantTy::new("(iiay)") {
        Ok(element) => Variant::array_from_iter_with_type(element, items),
        Err(_) => empty_pixmap_array(),
    }
}

fn empty_pixmap_array() -> Variant {
    match VariantTy::new("(iiay)") {
        Ok(element) => Variant::array_from_iter_with_type(element, std::iter::empty::<Variant>()),
        Err(_) => Variant::array_from_iter::<Variant>(std::iter::empty::<Variant>()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action_hooks() -> (Hooks, mpsc::UnboundedReceiver<TrayAction>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (
            Hooks {
                open_main_visible: Rc::new(|| true),
                dispatch: Rc::new(move |action| tx.send(action).unwrap()),
            },
            rx,
        )
    }

    fn prop_string(props: &Variant, key: &str) -> Option<String> {
        let dict = VariantDict::new(Some(props));
        dict.lookup_value(key, None).and_then(|value| value.get())
    }

    fn child_id(layout: &Variant) -> i32 {
        layout.child_value(0).get::<i32>().expect("layout id")
    }

    #[test]
    fn pixmaps_use_network_byte_order_argb_and_have_requested_sizes() {
        let array = pixmap_array();
        assert_eq!(array.type_().as_str(), "a(iiay)");
        assert_eq!(array.n_children(), 2);
        let mut sizes = Vec::new();
        for index in 0..2 {
            let entry = array.child_value(index);
            let width = entry.child_value(0).get::<i32>().expect("width");
            let height = entry.child_value(1).get::<i32>().expect("height");
            let data = entry.child_value(2).get::<Vec<u8>>().expect("data");
            assert_eq!(width, height);
            sizes.push(width);
            assert_eq!(data.len(), (width * height * 4) as usize);
            let w = width as usize;
            let h = height as usize;
            for corner in [0, (w - 1) * 4, (h - 1) * w * 4, (w * h - 1) * 4] {
                assert_eq!(data[corner], 0, "size {width} corner {corner} is opaque");
            }
            let center = ((height / 2 * width + width / 2) * 4) as usize;
            assert_eq!(data[center], 255);
            let pixels = data.as_chunks::<4>().0;
            let has_bubble = pixels
                .iter()
                .any(|px| px[0] > 220 && px[1] > 240 && px[2] > 235 && px[3] > 215);
            let has_outline = pixels
                .iter()
                .any(|px| px[0] > 220 && px[3] > 100 && px[3] > px[1] && px[2] > px[1]);
            let has_face = pixels
                .iter()
                .any(|px| px[0] > 220 && px[1] < 80 && px[2] < 90 && px[3] < 90);
            assert!(has_bubble, "size {width} missing the bubble fill pixels");
            assert!(has_outline, "size {width} missing the teal outline pixels");
            assert!(has_face, "size {width} missing the dark face pixels");
        }
        assert_eq!(sizes, [32, 64]);
    }

    #[test]
    fn tooltip_and_menu_properties_have_the_documented_wire_types() {
        let tooltip = sni_property("ToolTip");
        assert_eq!(tooltip.type_().as_str(), "(sa(iiay)ss)");
        assert_eq!(sni_property("Menu").type_().as_str(), "o");
        assert_eq!(sni_property("IconPixmap").type_().as_str(), "a(iiay)");
        assert_eq!(menu_property("Version").get::<u32>(), Some(3));
        assert_eq!(menu_property("IconThemePath").type_().as_str(), "as");
    }

    #[test]
    fn menu_layout_exposes_the_settings_entry_in_order() {
        let (hooks, _) = action_hooks();
        let layout = layout_variant(0, -1, &[], &hooks).expect("root layout");
        assert_eq!(layout.type_().as_str(), "(ia{sv}av)");
        assert_eq!(child_id(&layout), 0);
        let children = layout.child_value(2);
        assert_eq!(children.type_().as_str(), "av");
        assert_eq!(children.n_children(), MENU_ORDER.len());
        let labels: Vec<String> = (0..children.n_children())
            .map(|index| {
                let entry = children
                    .child_value(index)
                    .as_variant()
                    .expect("unboxed layout variant");
                let props = entry.child_value(1);
                prop_string(&props, "label")
                    .or_else(|| prop_string(&props, "type"))
                    .unwrap_or_default()
            })
            .collect();
        assert_eq!(
            labels,
            [
                i18n::t("wt.tray.menu_open_main"),
                i18n::t("wt.tray.menu_quick_prompt"),
                i18n::t("wt.prompt.big_bang"),
                i18n::t("wt.tray.menu_reset_position"),
                i18n::t("wt.tray.menu_settings"),
                i18n::t("wt.tray.menu_reload"),
                i18n::t("wt.tray.menu_reconnect"),
                "separator".to_owned(),
                i18n::t("wt.tray.menu_quit"),
            ]
        );
    }

    #[test]
    fn layout_depth_zero_hides_children_and_property_filter_limits_keys() {
        let (hooks, _) = action_hooks();
        let shallow = layout_variant(0, 0, &[], &hooks).expect("root layout");
        assert_eq!(shallow.child_value(2).n_children(), 0);
        let filtered = layout_variant(1, 0, &["label".to_owned()], &hooks).expect("item layout");
        let props = filtered.child_value(1);
        assert_eq!(
            prop_string(&props, "label"),
            Some(i18n::t("wt.tray.menu_open_main"))
        );
        let props_dict = VariantDict::new(Some(&props));
        assert_eq!(
            props_dict
                .lookup_value("visible", None)
                .and_then(|value| value.get::<bool>()),
            None
        );
    }

    #[test]
    fn documented_menu_ids_trigger_the_matching_actions() {
        let (mut hooks, mut rx) = action_hooks();
        hooks.open_main_visible = Rc::new(|| false);
        let children = layout_variant(0, -1, &[], &hooks).unwrap().child_value(2);
        let ids: Vec<_> = (0..children.n_children())
            .map(|i| child_id(&children.child_value(i).as_variant().unwrap()))
            .collect();
        assert_eq!(ids, [2, 9, 7, 6, 8, 3, 4, 5]);
        for (id, action) in [
            (2, TrayAction::QuickPrompt),
            (7, TrayAction::ResetPosition),
            (8, TrayAction::ReloadConfig),
            (9, TrayAction::BigBang),
            (5, TrayAction::Quit),
        ] {
            dispatch_action(&hooks, action_for(id));
            assert_eq!(rx.try_recv().unwrap(), action);
        }
        dispatch_action(&hooks, action_for(4));
        assert!(rx.try_recv().is_err());
    }
}

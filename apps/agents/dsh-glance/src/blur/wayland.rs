//! 与 GTK 共用一条 Wayland 连接的最小 libwayland-client 绑定。
//!
//! 协议请求一律经 `build.rs` 生成的头文件与 C shim 发出，这里不手写任何 opcode 或能力位；
//! 探测走独立事件队列，避免同步 roundtrip 派发 GTK 默认队列上的事件。

use gdk4_wayland_sys::{
    gdk_wayland_display_get_type, gdk_wayland_display_get_wl_compositor,
    gdk_wayland_display_get_wl_display, gdk_wayland_surface_force_next_commit,
    gdk_wayland_surface_get_type, gdk_wayland_surface_get_wl_surface, GdkWaylandDisplay,
    GdkWaylandSurface,
};
use gtk4::gdk;
use gtk4::glib::translate::FromGlib;
use gtk4::glib::WeakRef;
use gtk4::prelude::*;
use std::cell::RefCell;
use std::ffi::{c_char, c_void, CStr};
use std::ptr;
use std::rc::Rc;

/// 模糊区域远大于任何实际窗口；协议保证合成器会把它裁剪到 surface 尺寸。
const REGION_SIZE: i32 = 1 << 14;

/// 合成器此刻是否提供带 blur 能力的 ext-background-effect-v1；启动日志用。
pub(super) fn availability(display: &gdk::Display) -> Result<(), &'static str> {
    // SAFETY: 只读取 GDK Wayland display 的 GType 常量。
    let wayland_display = unsafe { glib::Type::from_glib(gdk_wayland_display_get_type()) };
    if !display.type_().is_a(wayland_display) {
        return Err("the display is not Wayland");
    }
    let display = display.as_ptr().cast::<GdkWaylandDisplay>();
    // SAFETY: 类型已确认；本函数只在 GTK 主线程上调用，期间没有别的线程派发这条连接。
    unsafe { Probe::open(gdk_wayland_display(display)?).map(|_| ()) }
}

/// 向合成器登记模糊；窗口尚未映射或协商失败时保留透明外观。
pub(super) fn request(window: &gtk4::Window, effect: &Rc<RefCell<Option<Rc<Effect>>>>) {
    if !window.is_mapped() {
        return;
    }
    let Some(surface) = window.surface() else {
        log::info!("blur unavailable: the window has no surface yet");
        return;
    };
    // 同一 surface 再次映射时只重发区域：合成器会对同一 surface 的第二个 effect 报
    // background_effect_exists 并断开连接，而 unmap 后旧区域是否保留属于合成器实现细节。
    let kept = effect
        .borrow()
        .as_ref()
        .filter(|current| current.matches(surface.as_ref()))
        .cloned();
    let outcome = match kept {
        // SAFETY: current 来自此前成功的登记；matches 刚确认是同一个仍属于这条连接的
        // surface，本函数又只在 GTK 主线程上调用。
        Some(current) => unsafe { current.set_blur_region() }.map(|()| current),
        None => register(window, surface.as_ref()),
    };
    match outcome {
        Ok(registered) => {
            // GDK 在下一次提交 surface 时应用双缓冲的模糊区域。
            registered.force_commit(surface.as_ref());
            window.queue_draw();
            log::info!("blur: active via ext-background-effect-v1");
            *effect.borrow_mut() = Some(registered);
        }
        Err(reason) => {
            *effect.borrow_mut() = None;
            log::info!("blur unavailable: {reason}; falling back to plain translucency");
        }
    }
}

/// GDK Wayland display 底层的 libwayland 连接。
///
/// # Safety
///
/// `display` 必须指向 GDK Wayland display。
unsafe fn gdk_wayland_display(
    display: *mut GdkWaylandDisplay,
) -> Result<*mut WlDisplay, &'static str> {
    let display = gdk_wayland_display_get_wl_display(display).cast::<WlDisplay>();
    if display.is_null() {
        Err("GDK exposed no Wayland display")
    } else {
        Ok(display)
    }
}

/// 给已映射窗口的 surface 登记模糊区域。
fn register(window: &gtk4::Window, surface: &gdk::Surface) -> Result<Rc<Effect>, &'static str> {
    // SAFETY: 只读取 GDK Wayland surface 的 GType 常量。
    let wayland_surface = unsafe { glib::Type::from_glib(gdk_wayland_surface_get_type()) };
    if !surface.type_().is_a(wayland_surface) {
        return Err("the surface is not a Wayland surface");
    }
    // SAFETY: 只读取 GDK Wayland display 的 GType 常量。
    let wayland_display = unsafe { glib::Type::from_glib(gdk_wayland_display_get_type()) };
    let display = gtk4::prelude::WidgetExt::display(window);
    if !display.type_().is_a(wayland_display) {
        return Err("the display is not Wayland");
    }
    // SAFETY: 两个 GType 均已确认；只在 GTK 主线程调用，期间没有别的线程派发这条连接，
    // 且调用点不在 wl_display_prepare_read 的 prepared-to-read 状态（见 Probe::open）。
    unsafe {
        let display = display.as_ptr().cast::<GdkWaylandDisplay>();
        let compositor = gdk_wayland_display_get_wl_compositor(display).cast::<WlCompositor>();
        let wl_surface =
            gdk_wayland_surface_get_wl_surface(surface.as_ptr().cast::<GdkWaylandSurface>())
                .cast::<WlSurface>();
        if compositor.is_null() || wl_surface.is_null() {
            return Err("GDK exposed no Wayland compositor or surface");
        }
        let display = gdk_wayland_display(display)?;
        Probe::open(display)?.register(display, compositor, wl_surface, surface)
    }
}

/// 独立于 GTK 默认队列的事件队列；最后一份引用消失时销毁。
#[derive(Debug)]
struct Queue(*mut WlEventQueue);

impl Drop for Queue {
    fn drop(&mut self) {
        // SAFETY: 引用它的 manager 与 effect 都先于最后一份引用销毁。
        unsafe { wl_event_queue_destroy(self.0) }
    }
}

/// 探测期间的临时状态：独立事件队列，以及其中已绑定的 manager 与它通告的 blur 能力。
struct Probe {
    heard: Box<Heard>,
    queue: Rc<Queue>,
}

/// listener 回调写入的内容。
struct Heard {
    manager: *mut WlManager,
    manager_listener: *mut c_void,
    blur: bool,
}

impl Probe {
    /// 在独立事件队列上找出 ext-background-effect-v1 manager 并读出它通告的 blur 能力。
    ///
    /// # Safety
    ///
    /// `display` 必须是有效的 libwayland 连接，期间不得有其他线程派发它；调用线程也不得处于
    /// `wl_display_prepare_read` 的 prepared-to-read 状态（roundtrip 内部走 dispatch_queue，
    /// 这种状态下会死锁）。现有调用点只在 GTK 主循环的 map/unrealize 回调或启动日志里同步调用，
    /// GTK 4.22 的 Wayland GSource 在派发回调前会配对 read_events/cancel_read。
    unsafe fn open(display: *mut WlDisplay) -> Result<Self, &'static str> {
        let queue = wl_display_create_queue(display);
        if queue.is_null() {
            return Err("could not create a Wayland event queue");
        }
        let mut probe = Probe {
            // 放在堆上：listener 的 data 指向它，Probe 自身移动后回调仍写有效内存。
            heard: Box::new(Heard {
                manager: ptr::null_mut(),
                manager_listener: ptr::null_mut(),
                blur: false,
            }),
            queue: Rc::new(Queue(queue)),
        };
        let data = ptr::from_mut(&mut *probe.heard).cast::<c_void>();
        // display wrapper 让 registry 落在独立队列上，不改变 GTK 自己的 display 代理。
        let wrapper = wl_proxy_create_wrapper(display.cast());
        if wrapper.is_null() {
            return Err("could not create a Wayland display wrapper");
        }
        wl_proxy_set_queue(wrapper, queue);
        let registry = dsh_wl_display_get_registry(wrapper);
        wl_proxy_wrapper_destroy(wrapper);
        if registry.is_null() {
            return Err("could not request the Wayland registry");
        }
        let listener = dsh_wl_registry_listen(registry, data, on_global, on_global_remove);
        if listener.is_null() {
            wl_proxy_destroy(registry.cast());
            return Err("could not listen to the Wayland registry");
        }
        let answered = wl_display_roundtrip_queue(display, queue) >= 0;
        wl_proxy_destroy(registry.cast());
        dsh_wl_registry_listener_destroy(listener);
        if !answered {
            return Err("the compositor did not answer the registry probe");
        }
        if probe.heard.manager.is_null() {
            return Err("the compositor does not offer ext-background-effect-v1");
        }
        // capabilities 在 bind 时由合成器主动发送；这次往返只派发探测队列。
        if wl_display_roundtrip_queue(display, queue) < 0 {
            return Err("the compositor did not answer the capabilities probe");
        }
        if !probe.heard.blur {
            return Err("the compositor does not advertise the blur capability");
        }
        Ok(probe)
    }

    /// 用已确认能力的 manager 给 surface 登记模糊区域，并把队列交给返回的句柄。
    ///
    /// # Safety
    ///
    /// 同 [`Self::open`]；`compositor` 与 `surface` 必须来自同一条连接，且该 `surface` 当前
    /// 还没有 background effect（同一个 surface 重复 `get_background_effect` 会触发协议的
    /// `background_effect_exists` 并断开连接）。
    unsafe fn register(
        self,
        display: *mut WlDisplay,
        compositor: *mut WlCompositor,
        surface: *mut WlSurface,
        gdk_surface: &gdk::Surface,
    ) -> Result<Rc<Effect>, &'static str> {
        let effect = dsh_wl_manager_get_effect(self.heard.manager, surface);
        if effect.is_null() {
            return Err("the compositor did not create a background effect");
        }
        let registered = Effect {
            display,
            compositor,
            surface,
            gdk_surface: gdk_surface.downgrade(),
            effect,
            queue: Rc::clone(&self.queue),
        };
        // 失败时 registered 先于 self 析构：effect 归还之后才销毁 manager 和队列。
        match registered.set_blur_region() {
            Ok(()) => Ok(Rc::new(registered)),
            Err(reason) => Err(reason),
        }
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        // SAFETY: manager 与它的 listener 由 Heard 独占；registry 代理已销毁，不会再有探测回调。
        unsafe {
            if !self.heard.manager.is_null() {
                dsh_wl_manager_destroy(self.heard.manager);
            }
            if !self.heard.manager_listener.is_null() {
                dsh_wl_manager_listener_destroy(self.heard.manager_listener);
            }
        }
    }
}

/// 一次已登记的模糊；GDK surface 销毁时随之归还。
#[derive(Debug)]
pub(super) struct Effect {
    display: *mut WlDisplay,
    compositor: *mut WlCompositor,
    surface: *mut WlSurface,
    gdk_surface: WeakRef<gdk::Surface>,
    effect: *mut WlEffect,
    queue: Rc<Queue>,
}

impl Effect {
    /// 把覆盖整窗的模糊区域设为 pending 状态，并往返一次确认合成器接受了这串请求。
    ///
    /// # Safety
    ///
    /// 连接、surface 与 compositor 必须仍然有效且属于同一条连接；期间不得有其他线程派发这条
    /// 连接，调用线程也不得处于 prepared-to-read 状态（同 [`Probe::open`]）。
    pub(super) unsafe fn set_blur_region(&self) -> Result<(), &'static str> {
        let region = dsh_wl_compositor_create_region(self.compositor);
        if region.is_null() {
            return Err("the compositor did not create a blur region");
        }
        dsh_wl_region_add(region, 0, 0, REGION_SIZE, REGION_SIZE);
        dsh_wl_effect_set_blur_region(self.effect, region);
        // set_blur_region 按值复制区域，wl_region 可以立即销毁。
        dsh_wl_region_destroy(region);
        if wl_display_roundtrip_queue(self.display, self.queue.0) < 0 {
            return Err("the compositor rejected the blur region");
        }
        Ok(())
    }

    /// GDK surface 仍有效时将其下次提交标为必须执行。
    pub(super) fn force_commit(&self, surface: &gdk::Surface) {
        // SAFETY: 只读取 GDK Wayland surface 的 GType 常量。
        let wayland_surface = unsafe { glib::Type::from_glib(gdk_wayland_surface_get_type()) };
        if !surface.type_().is_a(wayland_surface) {
            return;
        }
        // SAFETY: 类型检查已确认该 GdkSurface 是 GDK Wayland surface，且由调用方保证仍有效。
        unsafe {
            gdk_wayland_surface_force_next_commit(surface.as_ptr().cast::<GdkWaylandSurface>());
        }
    }

    /// 这个 effect 是否登记在给定的 GDK surface 上。
    pub(super) fn matches(&self, surface: &gdk::Surface) -> bool {
        let same_gdk_surface = self
            .gdk_surface
            .upgrade()
            .is_some_and(|stored| stored.as_ptr() == surface.as_ptr());
        if !same_gdk_surface {
            return false;
        }
        // SAFETY: 只读取 GDK Wayland surface 的 GType 常量。
        let wayland_surface = unsafe { glib::Type::from_glib(gdk_wayland_surface_get_type()) };
        surface.type_().is_a(wayland_surface)
            // SAFETY: 类型已确认且 GDK 对象同一；这里只读取 GDK 管理的底层指针。
            && unsafe {
                gdk_wayland_surface_get_wl_surface(surface.as_ptr().cast::<GdkWaylandSurface>())
                    .cast::<WlSurface>()
                    == self.surface
            }
    }
}

impl Drop for Effect {
    fn drop(&mut self) {
        // 协议对象带 destructor：请求发出后 libwayland-client 一并释放代理。
        // SAFETY: effect 由本结构独占，队列随后才随最后一份引用销毁。
        unsafe { dsh_wl_effect_destroy(self.effect) }
    }
}

unsafe extern "C" fn on_global(
    data: *mut c_void,
    registry: *mut WlRegistry,
    name: u32,
    interface_name: *const c_char,
    version: u32,
) {
    // SAFETY: data 指向 Probe 放在堆上的 Heard，探测期间一直有效；两个接口名都是
    // libwayland 持有的以 NUL 结尾的字符串。
    unsafe {
        let heard = &mut *data.cast::<Heard>();
        if !heard.manager.is_null()
            || CStr::from_ptr(interface_name) != CStr::from_ptr(dsh_wl_manager_interface_name())
        {
            return;
        }
        heard.manager = dsh_wl_registry_bind_manager(registry, name, version);
        if !heard.manager.is_null() {
            heard.manager_listener = dsh_wl_manager_listen(heard.manager, data, on_capabilities);
            if heard.manager_listener.is_null() {
                dsh_wl_manager_destroy(heard.manager);
                heard.manager = ptr::null_mut();
            }
        }
    }
}

unsafe extern "C" fn on_global_remove(_: *mut c_void, _: *mut WlRegistry, _: u32) {}

unsafe extern "C" fn on_capabilities(data: *mut c_void, _: *mut WlManager, flags: u32) {
    // SAFETY: 见 on_global。
    unsafe {
        let heard = &mut *data.cast::<Heard>();
        heard.blur = dsh_wl_capabilities_have_blur(flags) != 0;
    }
}

#[repr(C)]
struct WlProxy {
    _private: [u8; 0],
}

#[repr(C)]
struct WlDisplay {
    _private: [u8; 0],
}

#[repr(C)]
struct WlEventQueue {
    _private: [u8; 0],
}

#[repr(C)]
struct WlRegistry {
    _private: [u8; 0],
}

#[repr(C)]
struct WlManager {
    _private: [u8; 0],
}

#[repr(C)]
struct WlEffect {
    _private: [u8; 0],
}

#[repr(C)]
struct WlCompositor {
    _private: [u8; 0],
}

#[repr(C)]
struct WlSurface {
    _private: [u8; 0],
}

#[repr(C)]
struct WlRegion {
    _private: [u8; 0],
}

extern "C" {
    fn wl_proxy_create_wrapper(proxy: *mut WlProxy) -> *mut WlProxy;
    fn wl_proxy_wrapper_destroy(proxy_wrapper: *mut WlProxy);
    fn wl_proxy_set_queue(proxy: *mut WlProxy, queue: *mut WlEventQueue);
    fn wl_proxy_destroy(proxy: *mut WlProxy);
    fn wl_display_create_queue(display: *mut WlDisplay) -> *mut WlEventQueue;
    fn wl_display_roundtrip_queue(display: *mut WlDisplay, queue: *mut WlEventQueue) -> i32;
    fn wl_event_queue_destroy(queue: *mut WlEventQueue);

    fn dsh_wl_display_get_registry(display_wrapper: *mut WlProxy) -> *mut WlRegistry;
    fn dsh_wl_manager_interface_name() -> *const c_char;
    fn dsh_wl_registry_bind_manager(
        registry: *mut WlRegistry,
        name: u32,
        version: u32,
    ) -> *mut WlManager;
    fn dsh_wl_registry_listen(
        registry: *mut WlRegistry,
        state: *mut c_void,
        on_global: unsafe extern "C" fn(*mut c_void, *mut WlRegistry, u32, *const c_char, u32),
        on_global_remove: unsafe extern "C" fn(*mut c_void, *mut WlRegistry, u32),
    ) -> *mut c_void;
    fn dsh_wl_registry_listener_destroy(listener: *mut c_void);
    fn dsh_wl_manager_listen(
        manager: *mut WlManager,
        state: *mut c_void,
        on_capabilities: unsafe extern "C" fn(*mut c_void, *mut WlManager, u32),
    ) -> *mut c_void;
    fn dsh_wl_manager_listener_destroy(listener: *mut c_void);
    fn dsh_wl_capabilities_have_blur(flags: u32) -> i32;
    fn dsh_wl_manager_destroy(manager: *mut WlManager);
    fn dsh_wl_manager_get_effect(manager: *mut WlManager, surface: *mut WlSurface)
        -> *mut WlEffect;
    fn dsh_wl_effect_destroy(effect: *mut WlEffect);
    fn dsh_wl_effect_set_blur_region(effect: *mut WlEffect, region: *mut WlRegion);
    fn dsh_wl_compositor_create_region(compositor: *mut WlCompositor) -> *mut WlRegion;
    fn dsh_wl_region_add(region: *mut WlRegion, x: i32, y: i32, width: i32, height: i32);
    fn dsh_wl_region_destroy(region: *mut WlRegion);
}

#[cfg(test)]
mod tests {
    use super::{dsh_wl_capabilities_have_blur, dsh_wl_manager_interface_name};
    use std::ffi::CStr;

    /// 生成头文件里的接口名与能力位确实接到了 Rust 这一侧。
    #[test]
    fn the_shim_exposes_the_generated_protocol_constants() {
        // SAFETY: 两个函数只读取链接进来的常量。
        let name = unsafe { CStr::from_ptr(dsh_wl_manager_interface_name()) };
        assert_eq!(name.to_bytes(), b"ext_background_effect_manager_v1");
        for (flags, expected) in [(0, false), (1, true), (2, false), (3, true)] {
            // SAFETY: 只读取 flags 的位掩码，不接触指针。
            let blur = unsafe { dsh_wl_capabilities_have_blur(flags) } != 0;
            assert_eq!(blur, expected);
        }
    }
}

//! 桌宠窗口的 Wayland 输入区：用 `wl_surface.set_input_region` 把可点击范围限制到缩放后的角色包围盒。
//!
//! `gtk4-layer-shell 0.7` 没有输入区域的绑定，这里沿用了 `src/blur/wayland.rs` 的做法：
//! 经 `build.rs` 的 C shim 调用 libwayland-client，Rust 侧不手写协议数字。

use gdk4_wayland_sys::{
    gdk_wayland_display_get_type, gdk_wayland_display_get_wl_compositor,
    gdk_wayland_surface_force_next_commit, gdk_wayland_surface_get_type,
    gdk_wayland_surface_get_wl_surface, GdkWaylandDisplay, GdkWaylandSurface,
};
use gtk4::glib::translate::FromGlib;
use gtk4::prelude::*;

#[repr(C)]
struct WlSurface {
    _private: [u8; 0],
}

#[repr(C)]
struct WlCompositor {
    _private: [u8; 0],
}

extern "C" {
    fn dsh_wl_surface_set_input_region_box(
        surface: *mut WlSurface,
        compositor: *mut WlCompositor,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    );
}

/// 把窗口的输入区设为 `(x, y, width, height)` 并让 GDK 在下次提交时应用。
/// 不是 Wayland surface 或拿不到底层指针时返回 false，由调用方走裁剪退路。
pub(super) fn set_input_region(
    window: &gtk4::Window,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> bool {
    let Some(surface) = window.surface() else {
        return false;
    };
    // SAFETY: 只读取 GDK Wayland surface 的 GType 常量。
    let wayland_surface = unsafe { glib::Type::from_glib(gdk_wayland_surface_get_type()) };
    if !surface.type_().is_a(wayland_surface) {
        return false;
    }
    // SAFETY: 只读取 GDK Wayland display 的 GType 常量。
    let wayland_display = unsafe { glib::Type::from_glib(gdk_wayland_display_get_type()) };
    let display = gtk4::prelude::WidgetExt::display(window);
    if !display.type_().is_a(wayland_display) {
        return false;
    }
    // SAFETY: 类型已确认；只在 GTK 主线程调用，期间没有别的线程派发这条连接。
    unsafe {
        let compositor =
            gdk_wayland_display_get_wl_compositor(display.as_ptr().cast::<GdkWaylandDisplay>())
                .cast::<WlCompositor>();
        let wl_surface =
            gdk_wayland_surface_get_wl_surface(surface.as_ptr().cast::<GdkWaylandSurface>())
                .cast::<WlSurface>();
        if compositor.is_null() || wl_surface.is_null() {
            return false;
        }
        dsh_wl_surface_set_input_region_box(wl_surface, compositor, x, y, width, height);
        // 输入区是双缓冲状态，需要随下一次 wl_surface.commit 应用。
        gdk_wayland_surface_force_next_commit(surface.as_ptr().cast::<GdkWaylandSurface>());
    }
    window.queue_draw();
    true
}

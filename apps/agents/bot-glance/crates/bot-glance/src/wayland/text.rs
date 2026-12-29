//! `pangocairo` 极简安全封装：供原生 Wayland 气泡、进度卡片与徽章角标排版绘制中英混排文字。

use glib::translate::{FromGlibPtrFull, ToGlibPtr};

extern "C" {
    fn bg_pango_cairo_create_layout(cr: *mut cairo::ffi::cairo_t) -> *mut pango::ffi::PangoLayout;
    fn bg_pango_cairo_update_layout(
        cr: *mut cairo::ffi::cairo_t,
        layout: *mut pango::ffi::PangoLayout,
    );
    fn bg_pango_cairo_show_layout(
        cr: *mut cairo::ffi::cairo_t,
        layout: *mut pango::ffi::PangoLayout,
    );
}

pub fn create_layout(cr: &cairo::Context) -> pango::Layout {
    // SAFETY: `cr.to_raw_none()` 是有效 `cairo_t*`；`bg_pango_cairo_create_layout` 返回新拥有引用的 `PangoLayout*`。
    unsafe {
        let ptr = bg_pango_cairo_create_layout(cr.to_raw_none());
        pango::Layout::from_glib_full(ptr)
    }
}

pub fn update_layout(cr: &cairo::Context, layout: &pango::Layout) {
    // SAFETY: `cr` 与 `layout` 均是当前存活的有效 GLib/Cairo 对象指针。
    unsafe {
        bg_pango_cairo_update_layout(cr.to_raw_none(), layout.to_glib_none().0);
    }
}

pub fn show_layout(cr: &cairo::Context, layout: &pango::Layout) {
    // SAFETY: `cr` 与 `layout` 均是当前存活的有效 GLib/Cairo 对象指针。
    unsafe {
        bg_pango_cairo_show_layout(cr.to_raw_none(), layout.to_glib_none().0);
    }
}

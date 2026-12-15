//! 应用自己建的样式表怎么挂到显示器上。

use gtk4::prelude::*;

/// 把样式表挂到默认显示器上，并让它的明暗媒体查询跟随系统偏好。
pub fn install(provider: &gtk4::CssProvider, what: &str) {
    let Some(display) = gtk4::gdk::Display::default() else {
        log::warn!("{what}: no default display; stylesheet not installed");
        return;
    };
    gtk4::style_context_add_provider_for_display(
        &display,
        provider,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    if !follows_system_color_scheme(provider) {
        log::info!("{what}: the color scheme follows the theme variant");
    }
}

/// 把系统偏好绑到自己的样式表上。GTK 4.20 起每张样式表有自己的明暗属性，媒体查询只认它；GTK 只把
/// 系统偏好绑到主题样式表和用户的 gtk.css 上，应用自己的样式表得自己绑，否则样式表里的
/// `prefers-color-scheme: dark` 永远不成立。更早的 GTK 没有这个属性，媒体查询直接跟随
/// `gtk-application-prefer-dark-theme`，不用绑。返回绑上没有。
fn follows_system_color_scheme(provider: &gtk4::CssProvider) -> bool {
    let Some(settings) = gtk4::Settings::default() else {
        return false;
    };
    if provider.find_property("prefers-color-scheme").is_none() {
        return false;
    }
    settings
        .bind_property(
            "gtk-interface-color-scheme",
            provider,
            "prefers-color-scheme",
        )
        .flags(glib::BindingFlags::SYNC_CREATE)
        .build();
    true
}

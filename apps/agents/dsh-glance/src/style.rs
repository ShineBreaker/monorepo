//! 应用样式表安装与统一弹窗设计系统（遵循仓库根 `docs/DESIGN.md`）。
//!
//! 所有弹窗与原生浮层（快捷输入 / One Step、大爆炸 Big Bang、会话提醒条 Toast、
//! 桌宠气泡、右键 PopoverMenu、关于浮卡、主窗口状态/引导/查找条）共用同一套
//! 明暗双模高对比度实心表面令牌、圆角、边框、按钮层级与焦点环。

use gtk4::prelude::*;
use std::cell::OnceCell;

/// 明暗双模共享语义色板（严格遵循 `docs/DESIGN.md`：90% 中性实心面 / 9% 单色阶文字 / ≤1% 强调与语义色，
/// 所有文字均为纯实色，不靠降低透明度制造灰字，双模均满足 WCAG 2.2 AA 对比度）。
#[derive(Clone, Copy, Debug)]
struct SurfaceTokens {
    surface: &'static str,
    surface_subtle: &'static str,
    surface_hover: &'static str,
    border: &'static str,
    border_strong: &'static str,
    ink: &'static str,
    ink_secondary: &'static str,
    ink_muted: &'static str,
    accent: &'static str,
    accent_hover: &'static str,
    accent_soft: &'static str,
    accent_border: &'static str,
    on_accent: &'static str,
    success: &'static str,
    warning: &'static str,
    error: &'static str,
}

const LIGHT: SurfaceTokens = SurfaceTokens {
    surface: "#ffffff",
    surface_subtle: "#f3f5f8",
    surface_hover: "#e8ecf2",
    border: "alpha(#0f172a, 0.12)",
    border_strong: "alpha(#0f172a, 0.22)",
    ink: "#181b20",
    ink_secondary: "#4b5260",
    ink_muted: "#646c7a",
    accent: "#2563eb",
    accent_hover: "#1d4ed8",
    accent_soft: "alpha(#2563eb, 0.11)",
    accent_border: "alpha(#2563eb, 0.36)",
    on_accent: "#ffffff",
    success: "#16a34a",
    warning: "#d97706",
    error: "#dc2626",
};

const DARK: SurfaceTokens = SurfaceTokens {
    surface: "#1c1e24",
    surface_subtle: "#252831",
    surface_hover: "#2e323d",
    border: "alpha(#ffffff, 0.11)",
    border_strong: "alpha(#ffffff, 0.20)",
    ink: "#f0f2f5",
    ink_secondary: "#b0b7c3",
    ink_muted: "#8b93a2",
    accent: "#4f8cff",
    accent_hover: "#689eff",
    accent_soft: "alpha(#4f8cff, 0.16)",
    accent_border: "alpha(#4f8cff, 0.44)",
    on_accent: "#ffffff",
    success: "#34d399",
    warning: "#f59e0b",
    error: "#f87171",
};

fn themed_rules(t: SurfaceTokens) -> String {
    format!(
        r#"
.dsh-popup-card,
.dsh-prompt-card,
.dsh-toast-card,
.dsh-bigbang-card,
.dsh-about-card {{
    background-color: {surface};
    color: {ink};
    border: 1px solid {border};
}}
.dsh-prompt-card.drag-over,
.dsh-bigbang-card.drag-over {{
    border-color: {accent};
}}
.dsh-popup-title {{ color: {ink}; }}
.dsh-popup-subtitle,
.dsh-popup-muted {{ color: {ink_secondary}; }}
.dsh-popup-hint {{ color: {ink_muted}; }}
.dsh-btn-primary,
.dsh-prompt-send {{
    background-color: {accent};
    color: {on_accent};
}}
.dsh-btn-primary:hover:not(:disabled),
.dsh-prompt-send:hover:not(:disabled) {{
    background-color: {accent_hover};
}}
.dsh-btn-primary:disabled,
.dsh-prompt-send:disabled {{
    background-color: {surface_subtle};
    color: {ink_muted};
}}
.dsh-btn-secondary,
.dsh-prompt-open,
.dsh-prompt-new-chat {{
    border-color: {border_strong};
    background-color: {surface_subtle};
    color: {ink};
}}
.dsh-btn-secondary:hover:not(:disabled),
.dsh-prompt-open:hover:not(:disabled),
.dsh-prompt-new-chat:hover:not(:disabled) {{
    background-color: {surface_hover};
}}
.dsh-btn-ghost {{
    color: {ink_secondary};
}}
.dsh-btn-ghost:hover:not(:disabled) {{
    background-color: {surface_hover};
    color: {ink};
}}
.dsh-btn-icon,
.dsh-prompt-close,
.dsh-toast-close {{
    color: {ink_secondary};
}}
.dsh-btn-icon:hover,
.dsh-prompt-close:hover,
.dsh-toast-close:hover {{
    background-color: {surface_hover};
    color: {ink};
}}
.dsh-popup-card button:focus-visible,
.dsh-prompt-card button:focus-visible,
.dsh-bigbang-card button:focus-visible,
.dsh-toast-card button:focus-visible,
.dsh-about-card button:focus-visible,
.dsh-find-bar button:focus-visible,
.dsh-find-bar entry:focus-visible {{
    outline: 2px solid {accent};
    outline-offset: 2px;
}}
.dsh-chip,
.dsh-prompt-chip {{
    border-color: {border};
    background-color: {surface_subtle};
    color: {ink};
}}
.dsh-chip:hover,
.dsh-prompt-chip:hover {{
    background-color: {surface_hover};
    border-color: {border_strong};
}}
.dsh-chip-action {{
    border-color: {accent_border};
    background-color: {accent_soft};
    color: {accent};
}}
.dsh-chip-action:hover:not(:disabled) {{
    background-color: {accent};
    color: {on_accent};
    border-color: {accent};
}}
.dsh-chip-token {{
    border-color: {border};
    background-color: {surface_subtle};
    color: {ink};
}}
.dsh-chip-token:hover {{
    background-color: {surface_hover};
    border-color: {border_strong};
}}
.dsh-chip-token.is-selected {{
    background-color: {accent};
    border-color: {accent};
    color: {on_accent};
}}
.dsh-route-pill {{
    background-color: {surface_subtle};
    border-color: {border};
    color: {ink_secondary};
}}
.dsh-route-pill.is-bot {{
    background-color: {accent_soft};
    border-color: {accent_border};
    color: {accent};
}}
.dsh-segmented {{
    background-color: {surface_subtle};
    border-color: {border};
}}
.dsh-segmented button {{ color: {ink_secondary}; }}
.dsh-segmented button.is-active {{
    background-color: {surface};
    color: {ink};
}}
.dsh-prompt-text {{
    border-color: {border};
    background-color: {surface_subtle};
}}
.dsh-prompt-text:focus-within {{ border-color: {accent}; }}
.dsh-prompt-input,
.dsh-prompt-input text {{ color: {ink}; }}
.dsh-prompt-status {{ color: {ink_secondary}; }}
.dsh-prompt-status.dsh-prompt-error {{ color: {error}; }}
.dsh-bigbang-preview {{
    border-color: {border};
    background-color: {surface_subtle};
    color: {ink};
}}
.dsh-bigbang-preview:focus {{ border-color: {accent}; }}
.dsh-toast-accent {{ background-color: {accent}; }}
.dsh-toast-accent.is-needs-input {{ background-color: {warning}; }}
.dsh-toast-accent.is-error {{ background-color: {error}; }}
.dsh-toast-accent.is-done {{ background-color: {success}; }}
.dsh-toast-accent.is-info {{ background-color: {accent}; }}
.dsh-toast-title {{ color: {ink}; }}
.dsh-toast-status {{ color: {ink_secondary}; }}
.dsh-toast-badge {{
    background-color: {surface_subtle};
    border-color: {border};
    color: {ink_secondary};
}}
.dsh-pet-bubble {{
    background-color: {surface};
    color: {ink};
    border: 1px solid {border};
}}
popover.dsh-popover > contents {{
    background-color: {surface};
    color: {ink};
    border: 1px solid {border};
}}
popover.dsh-popover modelbutton {{ color: {ink}; }}
popover.dsh-popover modelbutton:hover,
popover.dsh-popover modelbutton:selected {{
    background-color: {surface_hover};
    color: {ink};
}}
popover.dsh-popover separator {{ background-color: {border}; }}
.dsh-find-bar {{
    background-color: {surface};
    color: {ink};
    border: 1px solid {border};
}}
.dsh-find-entry {{
    border-color: {border};
    background-color: {surface_subtle};
    color: {ink};
}}
.dsh-find-entry:focus {{ border-color: {accent}; }}
.dsh-find-count {{ color: {ink_muted}; }}
"#,
        surface = t.surface,
        surface_subtle = t.surface_subtle,
        surface_hover = t.surface_hover,
        border = t.border,
        border_strong = t.border_strong,
        ink = t.ink,
        ink_secondary = t.ink_secondary,
        ink_muted = t.ink_muted,
        accent = t.accent,
        accent_hover = t.accent_hover,
        accent_soft = t.accent_soft,
        accent_border = t.accent_border,
        on_accent = t.on_accent,
        success = t.success,
        warning = t.warning,
        error = t.error,
    )
}

/// 生成全应用共享的统一弹窗与浮层设计系统 CSS（兼容 GTK 4.12+）。
pub fn shared_css() -> String {
    let base = r#"
window.dsh-popup-window,
window.dsh-prompt-window,
window.dsh-toast-window,
window.dsh-bigbang-window,
window.dsh-about-window {
    background-color: transparent;
}
.dsh-popup-card,
.dsh-prompt-card,
.dsh-toast-card,
.dsh-bigbang-card,
.dsh-about-card {
    border-radius: 14px;
    padding: 12px;
    box-shadow: none;
}
.dsh-popup-title { font-size: 14px; font-weight: 600; }
.dsh-popup-subtitle,
.dsh-popup-muted,
.dsh-popup-hint { font-size: 12px; }
.dsh-btn-primary,
.dsh-prompt-send {
    min-height: 32px;
    padding: 4px 14px;
    border: none;
    border-radius: 8px;
    font-size: 13px;
    font-weight: 600;
    box-shadow: none;
    transition: background-color 120ms ease;
}
.dsh-btn-secondary,
.dsh-prompt-open,
.dsh-prompt-new-chat {
    min-height: 32px;
    padding: 4px 10px;
    border: 1px solid transparent;
    border-radius: 8px;
    font-size: 12px;
    font-weight: 500;
    box-shadow: none;
    transition: background-color 120ms ease, border-color 120ms ease;
}
.dsh-btn-ghost {
    min-height: 30px;
    padding: 4px 8px;
    border: 1px solid transparent;
    border-radius: 8px;
    background-color: transparent;
    font-size: 12px;
    font-weight: 500;
    box-shadow: none;
    transition: background-color 120ms ease, color 120ms ease;
}
.dsh-btn-icon,
.dsh-prompt-close,
.dsh-toast-close {
    min-width: 28px;
    min-height: 28px;
    padding: 0 6px;
    border: none;
    border-radius: 8px;
    background-color: transparent;
    font-size: 15px;
    font-weight: 600;
    box-shadow: none;
    transition: background-color 120ms ease, color 120ms ease;
}
.dsh-chip,
.dsh-prompt-chip {
    min-height: 26px;
    padding: 2px 10px;
    border-radius: 999px;
    border: 1px solid transparent;
    font-size: 12px;
    box-shadow: none;
    transition: background-color 120ms ease, border-color 120ms ease;
}
.dsh-chip-action {
    min-height: 26px;
    padding: 2px 10px;
    border-radius: 999px;
    border: 1px solid transparent;
    font-size: 12px;
    font-weight: 600;
    box-shadow: none;
    transition: background-color 120ms ease, border-color 120ms ease;
}
.dsh-chip-token {
    min-height: 28px;
    padding: 3px 10px;
    border-radius: 8px;
    border: 1px solid transparent;
    font-size: 13px;
    font-weight: 400;
    box-shadow: none;
    transition: background-color 100ms ease, border-color 100ms ease, color 100ms ease;
}
.dsh-chip-token.is-selected { font-weight: 600; }
.dsh-route-pill {
    padding: 2px 8px;
    border-radius: 999px;
    border: 1px solid transparent;
    font-size: 12px;
    font-weight: 500;
}
.dsh-segmented {
    border: 1px solid transparent;
    border-radius: 8px;
    padding: 2px;
}
.dsh-segmented button {
    min-height: 24px;
    padding: 2px 10px;
    border: none;
    border-radius: 6px;
    background-color: transparent;
    font-size: 12px;
    font-weight: 500;
    box-shadow: none;
}
.dsh-segmented button.is-active { font-weight: 600; }
.dsh-prompt-text {
    border: 1px solid transparent;
    border-radius: 10px;
    padding: 6px 8px;
}
.dsh-prompt-input,
.dsh-prompt-input text {
    background-color: transparent;
    font-size: 14px;
}
.dsh-prompt-status { font-size: 12px; }
.dsh-bigbang-preview {
    min-height: 34px;
    padding: 4px 10px;
    border: 1px solid transparent;
    border-radius: 8px;
    font-size: 13px;
}
.dsh-toast-card { padding: 10px 12px; border-radius: 14px; }
.dsh-toast-accent { min-width: 4px; border-radius: 999px; }
.dsh-toast-title { font-weight: 600; font-size: 13px; }
.dsh-toast-status { font-size: 12px; }
.dsh-toast-badge {
    padding: 1px 6px;
    border-radius: 999px;
    border: 1px solid transparent;
    font-size: 12px;
    font-weight: 600;
}
.dsh-pet-bubble { border-radius: 12px; box-shadow: none; }
popover.dsh-popover > contents {
    border-radius: 12px;
    padding: 6px;
    box-shadow: none;
}
popover.dsh-popover modelbutton {
    min-height: 30px;
    padding: 4px 12px;
    border-radius: 8px;
    font-size: 13px;
    transition: background-color 100ms ease;
}
popover.dsh-popover separator { margin: 4px 6px; }
.dsh-find-bar {
    border-radius: 12px;
    padding: 6px 10px;
    margin: 12px 16px 0 0;
}
.dsh-find-entry {
    min-width: 200px;
    min-height: 28px;
    padding: 2px 8px;
    border: 1px solid transparent;
    border-radius: 8px;
    font-size: 13px;
}
.dsh-find-count { font-size: 12px; min-width: 44px; }
"#;
    let light = themed_rules(LIGHT);
    let dark = themed_rules(DARK);
    format!("{base}\n{light}\n@media (prefers-color-scheme: dark) {{\n{dark}\n}}\n")
}

thread_local! {
    /// 全应用共享弹窗与浮层设计系统样式表；在同一显示器上只安装一次。
    static SHARED_PROVIDER: OnceCell<gtk4::CssProvider> = const { OnceCell::new() };
}

/// 安装全应用共享的统一弹窗与浮层设计系统样式表（幂等，同一线程只安装一次）。
pub fn install_shared() {
    SHARED_PROVIDER.with(|cell| {
        let _ = cell.get_or_init(|| {
            let provider = gtk4::CssProvider::new();
            provider.load_from_string(&shared_css());
            install(&provider, "shared popup design system");
            provider
        });
    });
}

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

#[cfg(test)]
mod tests {
    use super::shared_css;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn shared_popup_stylesheet_defines_unified_light_and_dark_surfaces() {
        let css = shared_css();
        for needle in [
            "@media (prefers-color-scheme: dark)",
            ".dsh-popup-card",
            ".dsh-prompt-card",
            ".dsh-bigbang-card",
            ".dsh-toast-card",
            ".dsh-about-card",
            ".dsh-pet-bubble",
            "popover.dsh-popover > contents",
            ".dsh-find-bar",
            ":focus-visible",
        ] {
            assert!(
                css.contains(needle),
                "missing shared CSS token/rule: {needle}"
            );
        }
    }

    #[test]
    fn shared_popup_stylesheet_parses_cleanly_in_gtk4() {
        let _ = crate::test_ui::on_gtk_thread(|| {
            let provider = gtk4::CssProvider::new();
            let errors: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
            let capture = Rc::clone(&errors);
            provider.connect_parsing_error(move |_, section, error| {
                capture
                    .borrow_mut()
                    .push(format!("{}: {}", section.to_str(), error.message()));
            });
            provider.load_from_string(&shared_css());
            assert!(
                errors.borrow().is_empty(),
                "GTK4 CSS parse errors: {:?}",
                errors.borrow()
            );
        });
    }
}

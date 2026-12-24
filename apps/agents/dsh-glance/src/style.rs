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
    accent_ink: &'static str,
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
    ink_muted: "#57606e",
    accent: "#1d4ed8",
    accent_hover: "#1e40af",
    accent_ink: "#1d4ed8",
    accent_soft: "alpha(#1d4ed8, 0.10)",
    accent_border: "alpha(#1d4ed8, 0.36)",
    on_accent: "#ffffff",
    success: "#15803d",
    warning: "#b45309",
    error: "#dc2626",
};

const DARK: SurfaceTokens = SurfaceTokens {
    surface: "#1c1e24",
    surface_subtle: "#252831",
    surface_hover: "#2e323d",
    border: "alpha(#ffffff, 0.12)",
    border_strong: "alpha(#ffffff, 0.22)",
    ink: "#f0f2f5",
    ink_secondary: "#b8bfcb",
    ink_muted: "#959eab",
    accent: "#2563eb",
    accent_hover: "#1d4ed8",
    accent_ink: "#93c5fd",
    accent_soft: "alpha(#3b82f6, 0.18)",
    accent_border: "alpha(#60a5fa, 0.48)",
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
button.dsh-btn-primary,
button.dsh-prompt-send,
.dsh-btn-primary,
.dsh-prompt-send {{
    background-image: none;
    background-color: {accent};
    color: {on_accent};
}}
button.dsh-btn-primary:hover:not(:disabled),
button.dsh-prompt-send:hover:not(:disabled),
.dsh-btn-primary:hover:not(:disabled),
.dsh-prompt-send:hover:not(:disabled) {{
    background-image: none;
    background-color: {accent_hover};
    color: {on_accent};
}}
button.dsh-btn-primary:disabled,
button.dsh-prompt-send:disabled,
.dsh-btn-primary:disabled,
.dsh-prompt-send:disabled {{
    background-image: none;
    background-color: {surface_subtle};
    color: {ink_muted};
}}
button.dsh-btn-secondary,
button.dsh-prompt-open,
button.dsh-prompt-new-chat,
.dsh-btn-secondary,
.dsh-prompt-open,
.dsh-prompt-new-chat {{
    background-image: none;
    border-color: {border_strong};
    background-color: {surface_subtle};
    color: {ink};
}}
button.dsh-btn-secondary:hover:not(:disabled),
button.dsh-prompt-open:hover:not(:disabled),
button.dsh-prompt-new-chat:hover:not(:disabled),
.dsh-btn-secondary:hover:not(:disabled),
.dsh-prompt-open:hover:not(:disabled),
.dsh-prompt-new-chat:hover:not(:disabled) {{
    background-image: none;
    background-color: {surface_hover};
}}
button.dsh-btn-ghost,
.dsh-btn-ghost {{
    background-image: none;
    background-color: transparent;
    color: {ink_secondary};
}}
button.dsh-btn-ghost:hover:not(:disabled),
.dsh-btn-ghost:hover:not(:disabled) {{
    background-image: none;
    background-color: {surface_hover};
    color: {ink};
}}
button.dsh-btn-icon,
button.dsh-prompt-close,
button.dsh-toast-close,
.dsh-btn-icon,
.dsh-prompt-close,
.dsh-toast-close {{
    background-image: none;
    background-color: transparent;
    color: {ink_secondary};
}}
button.dsh-btn-icon:hover,
button.dsh-prompt-close:hover,
button.dsh-toast-close:hover,
.dsh-btn-icon:hover,
.dsh-prompt-close:hover,
.dsh-toast-close:hover {{
    background-image: none;
    background-color: {surface_hover};
    color: {ink};
}}
.dsh-popup-card button:focus-visible,
.dsh-prompt-card button:focus-visible,
.dsh-bigbang-card button:focus-visible,
.dsh-toast-card button:focus-visible,
.dsh-about-card button:focus-visible,
.dsh-find-bar button:focus-visible,
.dsh-find-bar entry:focus-visible,
.dsh-bigbang-preview:focus-visible,
.dsh-status-card button:focus-visible {{
    outline: 2px solid {accent};
    outline-offset: 2px;
}}
button.dsh-chip,
button.dsh-prompt-chip,
.dsh-chip,
.dsh-prompt-chip {{
    background-image: none;
    border-color: {border};
    background-color: {surface_subtle};
    color: {ink};
}}
button.dsh-chip:hover,
button.dsh-prompt-chip:hover,
.dsh-chip:hover,
.dsh-prompt-chip:hover {{
    background-image: none;
    background-color: {surface_hover};
    border-color: {border_strong};
}}
button.dsh-chip-action,
.dsh-chip-action {{
    background-image: none;
    border-color: {accent_border};
    background-color: {accent_soft};
    color: {accent_ink};
}}
button.dsh-chip-action:hover:not(:disabled),
.dsh-chip-action:hover:not(:disabled) {{
    background-image: none;
    background-color: {accent};
    color: {on_accent};
    border-color: {accent};
}}
button.dsh-chip-token,
.dsh-chip-token {{
    background-image: none;
    border-color: {border};
    background-color: {surface_subtle};
    color: {ink};
}}
button.dsh-chip-token:hover,
.dsh-chip-token:hover {{
    background-image: none;
    background-color: {surface_hover};
    border-color: {border_strong};
}}
button.dsh-chip-token.is-selected,
.dsh-chip-token.is-selected {{
    background-image: none;
    background-color: {accent_soft};
    border-color: {accent};
    color: {accent_ink};
}}
.dsh-route-pill {{
    background-color: {surface_subtle};
    border-color: {border};
    color: {ink_secondary};
}}
.dsh-route-pill.is-bot {{
    background-color: {accent_soft};
    border-color: {accent_border};
    color: {accent_ink};
}}
.dsh-segmented {{
    background-color: {surface_subtle};
    border-color: {border};
}}
.dsh-segmented button {{
    background-image: none;
    background-color: transparent;
    color: {ink_secondary};
}}
.dsh-segmented button.is-active {{
    background-image: none;
    background-color: {surface};
    color: {ink};
}}
.dsh-prompt-text {{
    border-color: {border};
    background-color: {surface_subtle};
}}
.dsh-prompt-text:focus-within {{
    border-color: {accent};
    outline: 2px solid {accent_border};
    outline-offset: 1px;
}}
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
        accent_ink = t.accent_ink,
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
    use super::{shared_css, DARK, LIGHT};
    use std::cell::RefCell;
    use std::rc::Rc;

    fn parse_hex(hex: &str) -> (f64, f64, f64) {
        let h = hex.trim_start_matches('#');
        let r = u8::from_str_radix(&h[0..2], 16).unwrap_or(0) as f64 / 255.0;
        let g = u8::from_str_radix(&h[2..4], 16).unwrap_or(0) as f64 / 255.0;
        let b = u8::from_str_radix(&h[4..6], 16).unwrap_or(0) as f64 / 255.0;
        (r, g, b)
    }

    fn blend(fg: (f64, f64, f64), bg: (f64, f64, f64), alpha: f64) -> (f64, f64, f64) {
        (
            fg.0 * alpha + bg.0 * (1.0 - alpha),
            fg.1 * alpha + bg.1 * (1.0 - alpha),
            fg.2 * alpha + bg.2 * (1.0 - alpha),
        )
    }

    fn rel_luminance((r, g, b): (f64, f64, f64)) -> f64 {
        let lin = |c: f64| {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
    }

    fn contrast(a: (f64, f64, f64), b: (f64, f64, f64)) -> f64 {
        let (l1, l2) = (rel_luminance(a), rel_luminance(b));
        let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn shared_popup_tokens_meet_wcag_aa_contrast_in_both_modes() {
        for (name, t, soft_rgb, soft_alpha) in [
            ("light", LIGHT, parse_hex("#1d4ed8"), 0.10),
            ("dark", DARK, parse_hex("#3b82f6"), 0.18),
        ] {
            let surface = parse_hex(t.surface);
            let subtle = parse_hex(t.surface_subtle);
            let accent = parse_hex(t.accent);
            let accent_hover = parse_hex(t.accent_hover);
            let on_accent = parse_hex(t.on_accent);
            let accent_ink = parse_hex(t.accent_ink);
            let soft_on_surface = blend(soft_rgb, surface, soft_alpha);
            for (pair, ratio) in [
                ("ink/surface", contrast(parse_hex(t.ink), surface)),
                (
                    "ink_secondary/surface",
                    contrast(parse_hex(t.ink_secondary), surface),
                ),
                ("ink_muted/subtle", contrast(parse_hex(t.ink_muted), subtle)),
                ("on_accent/accent", contrast(on_accent, accent)),
                ("on_accent/accent_hover", contrast(on_accent, accent_hover)),
                (
                    "accent_ink/accent_soft",
                    contrast(accent_ink, soft_on_surface),
                ),
                ("error/surface", contrast(parse_hex(t.error), surface)),
            ] {
                assert!(
                    ratio >= 4.5,
                    "{name} {pair} contrast {ratio:.2}:1 is below WCAG AA 4.5:1"
                );
            }
        }
    }

    #[test]
    fn shared_popup_stylesheet_defines_unified_light_and_dark_surfaces() {
        let css = shared_css();
        for needle in [
            "@media (prefers-color-scheme: dark)",
            "background-image: none;",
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

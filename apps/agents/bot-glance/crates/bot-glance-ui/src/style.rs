//! 统一 UI 设计系统样式表（严格遵循仓库根 `docs/DESIGN.md`）：
//! - 只用 2 档字重（`400` / `700`），省去额外字重字体页映射；
//! - 全界面字号 ≥ `12px`，禁用降低透明度制造灰字，明暗双模全部实色令牌均满足 WCAG 2.2 AA；
//! - 90% 中性实心面 / 9% 单色字 / ≤1% 品牌青绿色强调与语义状态色，零粉彩块、零装饰图标瓷砖；
//! - 浅色模式浮层与卡片保留 1px 低对比细描边与极轻阴影，暗黑模式以表面亮度微抬区分层级；
//! - 完整兼容 `gtk-interface-color-scheme`、`gtk-application-prefer-dark-theme` 与 `GTK_THEME=...:dark`。

use gtk4::prelude::*;
use std::cell::OnceCell;

#[derive(Clone, Copy, Debug)]
struct Tokens {
    canvas: &'static str,
    sidebar: &'static str,
    surface: &'static str,
    surface_subtle: &'static str,
    surface_hover: &'static str,
    surface_focus: &'static str,
    border: &'static str,
    border_strong: &'static str,
    popup_shadow: &'static str,
    segment_track: &'static str,
    switch_off: &'static str,
    switch_off_hover: &'static str,
    divider: &'static str,
    ink: &'static str,
    ink_secondary: &'static str,
    ink_muted: &'static str,
    accent: &'static str,
    accent_hover: &'static str,
    accent_ink: &'static str,
    accent_soft: &'static str,
    on_accent: &'static str,
    success: &'static str,
    success_soft: &'static str,
    warning: &'static str,
    warning_soft: &'static str,
    error: &'static str,
    error_soft: &'static str,
}

const LIGHT: Tokens = Tokens {
    canvas: "#f5f6f8",
    sidebar: "#eef0f4",
    surface: "#ffffff",
    surface_subtle: "#f0f2f5",
    surface_hover: "#e6e9ef",
    surface_focus: "#ebeff4",
    border: "alpha(#0f172a, 0.10)",
    border_strong: "alpha(#0f172a, 0.16)",
    popup_shadow: "0 8px 24px alpha(#0f172a, 0.12), 0 1px 3px alpha(#0f172a, 0.08)",
    segment_track: "#e6e9ef",
    switch_off: "#788294",
    switch_off_hover: "#646e80",
    divider: "alpha(#0f172a, 0.08)",
    ink: "#14181f",
    ink_secondary: "#49515e",
    ink_muted: "#596272",
    accent: "#0f766e",
    accent_hover: "#115e59",
    accent_ink: "#0f6b63",
    accent_soft: "alpha(#0f766e, 0.10)",
    on_accent: "#ffffff",
    success: "#15803d",
    success_soft: "alpha(#15803d, 0.11)",
    warning: "#a16207",
    warning_soft: "alpha(#a16207, 0.12)",
    error: "#c81e1e",
    error_soft: "alpha(#c81e1e, 0.10)",
};

const DARK: Tokens = Tokens {
    canvas: "#14171c",
    sidebar: "#191c22",
    surface: "#1f232b",
    surface_subtle: "#272c36",
    surface_hover: "#303643",
    surface_focus: "#2c3340",
    border: "alpha(#ffffff, 0.09)",
    border_strong: "alpha(#ffffff, 0.15)",
    popup_shadow: "0 10px 28px alpha(#000000, 0.45), 0 1px 4px alpha(#000000, 0.30)",
    segment_track: "#171a20",
    switch_off: "#6c7689",
    switch_off_hover: "#7c879c",
    divider: "alpha(#ffffff, 0.08)",
    ink: "#eef1f6",
    ink_secondary: "#b5bcc9",
    ink_muted: "#959eab",
    accent: "#0f766e",
    accent_hover: "#118278",
    accent_ink: "#5eead4",
    accent_soft: "alpha(#14b8a6, 0.18)",
    on_accent: "#ffffff",
    success: "#34d399",
    success_soft: "alpha(#34d399, 0.16)",
    warning: "#fbbf24",
    warning_soft: "alpha(#fbbf24, 0.16)",
    error: "#f87171",
    error_soft: "alpha(#f87171, 0.16)",
};

fn themed_rules(t: Tokens) -> String {
    format!(
        r#"
window.bg-settings-window {{
    background-color: {canvas};
    color: {ink};
}}
.bg-settings-sidebar {{
    background-color: {sidebar};
    border-right: 1px solid {divider};
}}
.bg-settings-brand-title {{ color: {ink}; }}
.bg-settings-brand-ver {{ color: {ink_muted}; }}
button.bg-nav-item {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: transparent;
    color: {ink_secondary};
}}
button.bg-nav-item:hover {{
    background-image: none;
    background-color: {surface_hover};
    color: {ink};
}}
button.bg-nav-item.is-active {{
    background-image: none;
    background-color: {surface};
    color: {ink};
    border: 1px solid {border};
}}
.bg-card {{
    background-color: {surface};
    border: 1px solid {border};
}}
.bg-card-subtle {{
    background-color: {surface_subtle};
    border: 1px solid {border};
}}
.bg-divider {{
    background-color: {divider};
}}
.bg-title {{ color: {ink}; }}
.bg-heading {{ color: {ink}; }}
.bg-body {{ color: {ink}; }}
.bg-secondary {{ color: {ink_secondary}; }}
.bg-muted {{ color: {ink_muted}; }}
.bg-status-ok {{ color: {success}; background-color: {success_soft}; }}
.bg-status-warn {{ color: {warning}; background-color: {warning_soft}; }}
.bg-status-err {{ color: {error}; background-color: {error_soft}; }}
.bg-status-muted {{ color: {ink_secondary}; background-color: {surface_subtle}; }}
.bg-banner-err {{
    background-color: {error_soft};
    border: 1px solid {error};
    color: {error};
}}
.bg-banner-ok {{
    background-color: {success_soft};
    color: {success};
}}
.bg-popup-card {{
    background-color: {surface};
    color: {ink};
    border: 1px solid {border_strong};
    box-shadow: {popup_shadow};
}}
.bg-popup-card.drag-over {{
    background-color: {surface_focus};
    border-color: {accent};
}}
.bg-toast-bar.is-needs-input {{ background-color: {warning}; }}
.bg-toast-bar.is-error {{ background-color: {error}; }}
.bg-toast-bar.is-done {{ background-color: {success}; }}
.bg-toast-bar.is-info {{ background-color: {accent}; }}
.bg-toast-badge {{
    background-color: {surface_subtle};
    color: {ink_secondary};
}}
button.bg-btn-primary {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: {accent};
    color: {on_accent};
}}
button.bg-btn-primary:hover:not(:disabled) {{
    background-image: none;
    background-color: {accent_hover};
    color: {on_accent};
}}
button.bg-btn-primary:disabled {{
    background-image: none;
    background-color: {surface_subtle};
    color: {ink_muted};
}}
button.bg-btn-secondary {{
    background-image: none;
    border: 1px solid {border};
    box-shadow: none;
    background-color: {surface_subtle};
    color: {ink};
}}
button.bg-btn-secondary:hover:not(:disabled) {{
    background-image: none;
    background-color: {surface_hover};
}}
button.bg-btn-secondary:disabled {{
    background-image: none;
    background-color: {surface_subtle};
    color: {ink_muted};
}}
button.bg-btn-ghost {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: transparent;
    color: {ink_secondary};
}}
button.bg-btn-ghost:hover:not(:disabled) {{
    background-image: none;
    background-color: {surface_hover};
    color: {ink};
}}
button.bg-btn-danger {{
    background-image: none;
    border: 1px solid {error};
    box-shadow: none;
    background-color: transparent;
    color: {error};
}}
button.bg-btn-danger:hover:not(:disabled) {{
    background-image: none;
    background-color: {error_soft};
}}
.bg-segmented {{
    background-color: {segment_track};
    border: 1px solid {border};
}}
.bg-segmented button {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: transparent;
    color: {ink_secondary};
}}
.bg-segmented button:hover {{
    background-image: none;
    color: {ink};
}}
.bg-segmented button.is-active {{
    background-image: none;
    background-color: {surface};
    color: {ink};
    border: 1px solid {border};
}}
button.bg-chip {{
    background-image: none;
    border: 1px solid {border};
    box-shadow: none;
    background-color: {surface_subtle};
    color: {ink};
}}
button.bg-chip:hover:not(:disabled) {{
    background-image: none;
    background-color: {surface_hover};
}}
button.bg-chip.is-selected {{
    background-image: none;
    border-color: {accent};
    background-color: {accent};
    color: {on_accent};
}}
button.bg-chip.is-selected:hover {{
    background-image: none;
    background-color: {accent_hover};
}}
.bg-route-pill {{
    background-color: {surface_subtle};
    border: 1px solid {border};
    color: {ink};
}}
.bg-route-pill.is-bot {{
    background-color: {accent_soft};
    border-color: transparent;
    color: {accent_ink};
}}
entry.bg-entry,
.bg-entry {{
    background-image: none;
    border: 1px solid {border};
    box-shadow: none;
    background-color: {surface_subtle};
    color: {ink};
    caret-color: {accent};
}}
entry.bg-entry:focus-within,
.bg-entry:focus-within {{
    border-color: {accent};
    background-color: {surface_focus};
}}
.bg-prompt-scroll {{
    background-color: {surface_subtle};
    border: 1px solid {border};
}}
.bg-prompt-scroll:focus-within {{
    border-color: {accent};
    background-color: {surface_focus};
}}
.bg-prompt-input,
.bg-prompt-input text {{
    background-color: transparent;
    color: {ink};
    caret-color: {accent};
}}
switch.bg-switch {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: {switch_off};
}}
switch.bg-switch:hover {{
    background-color: {switch_off_hover};
}}
switch.bg-switch:checked {{
    background-color: {accent};
}}
switch.bg-switch:checked:hover {{
    background-color: {accent_hover};
}}
switch.bg-switch > slider {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: #ffffff;
}}
window.bg-settings-window spinbutton {{
    background-image: none;
    border: 1px solid {border};
    box-shadow: none;
    background-color: {surface_subtle};
    color: {ink};
}}
window.bg-settings-window spinbutton > text {{
    background-color: transparent;
    color: {ink};
    caret-color: {accent};
}}
window.bg-settings-window spinbutton > button {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: transparent;
    color: {ink_secondary};
}}
window.bg-settings-window spinbutton > button:hover {{
    background-color: {surface_hover};
    color: {ink};
}}
window.bg-settings-window scale trough {{
    background-image: none;
    background-color: {segment_track};
    border: none;
    min-height: 4px;
    border-radius: 999px;
}}
window.bg-settings-window scale highlight {{
    background-image: none;
    background-color: {accent};
    border: none;
    margin: 0;
    min-width: 0;
    min-height: 0;
    border-radius: 999px;
}}
window.bg-settings-window scale slider {{
    background-image: none;
    background-color: {surface};
    border: 2px solid {accent};
    box-shadow: none;
    min-width: 16px;
    min-height: 16px;
    border-radius: 999px;
}}
popover.bg-popover > contents {{
    background-color: {surface};
    color: {ink};
    border: 1px solid {border_strong};
    box-shadow: {popup_shadow};
}}
window button:focus-visible,
window entry:focus-visible,
window switch:focus-visible {{
    outline: 2px solid {accent};
    outline-offset: 2px;
}}
"#,
        canvas = t.canvas,
        sidebar = t.sidebar,
        surface = t.surface,
        surface_subtle = t.surface_subtle,
        surface_hover = t.surface_hover,
        surface_focus = t.surface_focus,
        border = t.border,
        border_strong = t.border_strong,
        popup_shadow = t.popup_shadow,
        segment_track = t.segment_track,
        switch_off = t.switch_off,
        switch_off_hover = t.switch_off_hover,
        divider = t.divider,
        ink = t.ink,
        ink_secondary = t.ink_secondary,
        ink_muted = t.ink_muted,
        accent = t.accent,
        accent_hover = t.accent_hover,
        accent_ink = t.accent_ink,
        accent_soft = t.accent_soft,
        on_accent = t.on_accent,
        success = t.success,
        success_soft = t.success_soft,
        warning = t.warning,
        warning_soft = t.warning_soft,
        error = t.error,
        error_soft = t.error_soft,
    )
}

pub fn shared_css() -> String {
    let base = r#"
window.bg-transparent-layer {
    background-color: transparent;
}
.bg-settings-sidebar {
    padding: 16px 12px;
    min-width: 176px;
}
.bg-settings-brand-title {
    font-size: 15px;
    font-weight: 700;
}
.bg-settings-brand-ver {
    font-size: 12px;
    font-weight: 400;
}
button.bg-nav-item {
    min-height: 36px;
    padding: 6px 12px;
    border-radius: 9px;
    font-size: 13px;
    font-weight: 400;
}
button.bg-nav-item.is-active {
    font-weight: 700;
}
.bg-settings-content {
    padding: 24px 28px 32px 28px;
}
.bg-title {
    font-size: 20px;
    font-weight: 700;
}
.bg-heading {
    font-size: 14px;
    font-weight: 700;
}
.bg-body {
    font-size: 13px;
    font-weight: 400;
}
.bg-secondary {
    font-size: 12px;
    font-weight: 400;
}
.bg-muted {
    font-size: 12px;
    font-weight: 400;
}
.bg-mono {
    font-family: monospace;
    font-size: 12px;
    font-variant-numeric: tabular-nums;
}
.bg-card {
    border-radius: 12px;
    padding: 16px;
}
.bg-card-subtle {
    border-radius: 10px;
    padding: 12px;
}
.bg-divider {
    min-height: 1px;
    margin: 2px 0;
}
.bg-status-pill {
    min-height: 22px;
    padding: 2px 9px;
    border-radius: 999px;
    font-size: 12px;
    font-weight: 700;
}
.bg-banner-err,
.bg-banner-ok {
    border-radius: 10px;
    padding: 10px 12px;
    font-size: 12px;
}
.bg-popup-card {
    border-radius: 14px;
    padding: 14px;
}
.bg-toast-card {
    border-radius: 12px;
    padding: 10px 12px;
}
.bg-toast-bar {
    min-width: 4px;
    border-radius: 999px;
}
.bg-toast-badge {
    padding: 1px 7px;
    border-radius: 999px;
    font-size: 12px;
    font-weight: 700;
}
button.bg-btn-primary,
button.bg-btn-secondary,
button.bg-btn-ghost,
button.bg-btn-danger {
    min-height: 34px;
    padding: 4px 14px;
    border-radius: 9px;
    font-size: 13px;
    font-weight: 700;
    transition: background-color 120ms ease;
}
button.bg-btn-ghost {
    font-weight: 400;
}
button.bg-btn-icon {
    min-width: 34px;
    min-height: 34px;
    padding: 0;
    border-radius: 8px;
}
.bg-segmented {
    border-radius: 10px;
    padding: 3px;
}
.bg-segmented button {
    min-height: 30px;
    padding: 4px 12px;
    border-radius: 7px;
    font-size: 13px;
    font-weight: 400;
}
.bg-segmented button.is-active {
    font-weight: 700;
}
button.bg-chip {
    min-height: 30px;
    padding: 4px 11px;
    border-radius: 999px;
    font-size: 12px;
    font-weight: 400;
}
button.bg-chip.is-selected {
    font-weight: 700;
}
.bg-route-pill {
    min-height: 30px;
    padding: 3px 10px;
    border-radius: 999px;
    font-size: 12px;
    font-weight: 700;
}
entry.bg-entry,
.bg-entry {
    min-height: 34px;
    padding: 4px 10px;
    border-radius: 9px;
    font-size: 13px;
}
.bg-prompt-scroll {
    border-radius: 10px;
    padding: 8px 10px;
}
.bg-prompt-input {
    font-size: 14px;
}
switch.bg-switch {
    min-width: 42px;
    min-height: 22px;
    padding: 2px;
    border-radius: 999px;
    transition: background-color 140ms ease;
}
switch.bg-switch > slider {
    min-width: 18px;
    min-height: 18px;
    margin: 0;
    border-radius: 999px;
}
window.bg-settings-window spinbutton {
    min-height: 34px;
    padding: 2px 3px 2px 6px;
    border-radius: 9px;
    font-size: 13px;
    font-variant-numeric: tabular-nums;
}
window.bg-settings-window spinbutton > text {
    min-width: 56px;
    padding: 0 6px;
}
window.bg-settings-window spinbutton > button {
    min-width: 28px;
    min-height: 28px;
    padding: 0;
    border-radius: 7px;
}
.bg-row {
    min-height: 40px;
}
popover.bg-popover > contents {
    border-radius: 12px;
    padding: 6px;
}
button.bg-menu-row {
    min-height: 34px;
    padding: 4px 10px;
    border-radius: 8px;
    font-size: 13px;
}
"#;
    let light = themed_rules(LIGHT);
    let dark = themed_rules(DARK);
    format!("{base}\n{light}\n@media (prefers-color-scheme: dark) {{\n{dark}\n}}\n")
}

thread_local! {
    static SHARED_PROVIDER: OnceCell<gtk4::CssProvider> = const { OnceCell::new() };
}

pub fn install_shared() {
    SHARED_PROVIDER.with(|cell| {
        let _ = cell.get_or_init(|| {
            let provider = gtk4::CssProvider::new();
            provider.load_from_string(&shared_css());
            if let Some(display) = gtk4::gdk::Display::default() {
                gtk4::style_context_add_provider_for_display(
                    &display,
                    &provider,
                    gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
                );
            }
            bind_color_scheme(&provider);
            provider
        });
    });
}

/// 判断当前会话是否为深色偏好：综合 `gtk-interface-color-scheme`、`gtk-application-prefer-dark-theme`、
/// `gtk-theme-name` 与 `GTK_THEME` 环境变量，彻底修复 `GTK_THEME=Adwaita:dark` 浅底白字错乱。
fn detect_prefers_dark(settings: &gtk4::Settings) -> bool {
    #[allow(
        deprecated,
        reason = "Compatibility with legacy gtk-application-prefer-dark-theme alongside GTK 4.20 color-scheme"
    )]
    if settings.is_gtk_application_prefer_dark_theme() {
        return true;
    }
    if settings.gtk_interface_color_scheme() == gtk4::InterfaceColorScheme::Dark {
        return true;
    }
    if let Some(theme) = settings.gtk_theme_name() {
        let lower = theme.as_str().to_ascii_lowercase();
        if lower.ends_with(":dark") || lower.ends_with("-dark") {
            return true;
        }
    }
    if let Ok(env_theme) = std::env::var("GTK_THEME") {
        let lower = env_theme.to_ascii_lowercase();
        if lower.ends_with(":dark") || lower.contains(":dark") || lower.ends_with("-dark") {
            return true;
        }
    }
    false
}

fn sync_provider_scheme(provider: &gtk4::CssProvider, settings: &gtk4::Settings) {
    let scheme = if detect_prefers_dark(settings) {
        gtk4::InterfaceColorScheme::Dark
    } else {
        gtk4::InterfaceColorScheme::Light
    };
    provider.set_prefers_color_scheme(scheme);
}

fn bind_color_scheme(provider: &gtk4::CssProvider) {
    let Some(settings) = gtk4::Settings::default() else {
        return;
    };
    sync_provider_scheme(provider, &settings);
    for prop in [
        "gtk-interface-color-scheme",
        "gtk-application-prefer-dark-theme",
        "gtk-theme-name",
    ] {
        let prov = provider.clone();
        settings.connect_notify_local(Some(prop), move |s, _| {
            sync_provider_scheme(&prov, s);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{shared_css, DARK, LIGHT};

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
    fn tokens_meet_wcag_aa_in_both_light_and_dark_modes() {
        for (name, t, soft_rgb, soft_alpha) in [
            ("light", LIGHT, parse_hex("#0f766e"), 0.10),
            ("dark", DARK, parse_hex("#14b8a6"), 0.18),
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
                ("ink/subtle", contrast(parse_hex(t.ink), subtle)),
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
                    "{name} {pair} contrast {ratio:.2}:1 < WCAG AA 4.5:1"
                );
            }
            let sw_ratio = contrast(parse_hex(t.switch_off), subtle);
            assert!(
                sw_ratio >= 3.0,
                "{name} switch_off/subtle contrast {sw_ratio:.2}:1 < 3.0:1"
            );
        }
    }

    #[test]
    fn css_uses_two_font_weights_and_no_sub_12px_text() {
        let css = shared_css();
        assert!(
            !css.contains("font-weight: 500"),
            "converge font weights to 400/700"
        );
        assert!(
            !css.contains("font-weight: 600"),
            "converge font weights to 400/700"
        );
        assert!(
            !css.contains("font-size: 11px"),
            "no text smaller than 12px"
        );
        assert!(
            !css.contains("font-size: 10px"),
            "no text smaller than 12px"
        );
        assert!(css.contains("@media (prefers-color-scheme: dark)"));
        assert!(css.contains("border: 1px solid"));
    }
}

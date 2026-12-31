//! 统一 UI 设计系统样式表（严格遵循仓库根 `docs/DESIGN.md`）：
//! - 只用 2 档字重（`400` / `700`），省去额外字重字体页映射；
//! - 全界面字号 ≥ `12px`，禁用降低透明度制造灰字，明暗双模全部实色令牌均满足 WCAG 2.2 AA；
//! - 90% 中性实心面 / 9% 单色字 / ≤1% 品牌青绿色强调与语义状态色，零粉彩块、零装饰图标瓷砖；
//! - 全面去线框化（无 `1px solid` 描边控件）：以多级实心表面色阶（画布 → 侧栏 → 卡片 → 控件底色）
//!   与浅色极轻抬升阴影区分层次，输入框/下拉框/微调框/次按钮/分段轨道统一无边框实心填充；
//! - 完整兼容 `gtk-interface-color-scheme`、`gtk-application-prefer-dark-theme` 与 `GTK_THEME=...:dark`。

use gtk4::prelude::*;
use std::cell::OnceCell;

/// 归一化 RGB 颜色（0.0–1.0），供设置中心 Cairo 绘图按明暗主题读取语义色，不在设置源码硬编码十六进制色值。
#[derive(Clone, Copy, Debug)]
pub struct Rgb(pub f64, pub f64, pub f64);

#[derive(Clone, Copy, Debug)]
pub struct CairoPalette {
    pub dark: bool,
    pub canvas: Rgb,
    pub surface: Rgb,
    pub surface_subtle: Rgb,
    pub track: Rgb,
    pub ink: Rgb,
    pub ink_secondary: Rgb,
    pub ink_muted: Rgb,
    pub accent: Rgb,
    pub accent_ink: Rgb,
    pub success: Rgb,
    pub warning: Rgb,
    pub error: Rgb,
    pub checker_a: Rgb,
    pub checker_b: Rgb,
}

fn parse_hex_rgb(hex: &str) -> Rgb {
    let h = hex.trim_start_matches('#');
    let r = u8::from_str_radix(&h[0..2], 16).unwrap_or(0) as f64 / 255.0;
    let g = u8::from_str_radix(&h[2..4], 16).unwrap_or(0) as f64 / 255.0;
    let b = u8::from_str_radix(&h[4..6], 16).unwrap_or(0) as f64 / 255.0;
    Rgb(r, g, b)
}

/// 返回与当前 GTK 明暗偏好同步的 Cairo 语义调色板。
pub fn cairo_palette() -> CairoPalette {
    let dark = gtk4::Settings::default().is_some_and(|s| detect_prefers_dark(&s));
    let t = if dark { &DARK } else { &LIGHT };
    CairoPalette {
        dark,
        canvas: parse_hex_rgb(t.canvas),
        surface: parse_hex_rgb(t.surface),
        surface_subtle: parse_hex_rgb(t.surface_subtle),
        track: parse_hex_rgb(t.segment_track),
        ink: parse_hex_rgb(t.ink),
        ink_secondary: parse_hex_rgb(t.ink_secondary),
        ink_muted: parse_hex_rgb(t.ink_muted),
        accent: parse_hex_rgb(t.accent),
        accent_ink: parse_hex_rgb(t.accent_ink),
        success: parse_hex_rgb(t.success),
        warning: parse_hex_rgb(t.warning),
        error: parse_hex_rgb(t.error),
        checker_a: if dark {
            Rgb(0.18, 0.21, 0.26)
        } else {
            Rgb(0.92, 0.94, 0.96)
        },
        checker_b: if dark {
            Rgb(0.14, 0.16, 0.20)
        } else {
            Rgb(0.86, 0.89, 0.93)
        },
    }
}

#[derive(Clone, Copy, Debug)]
struct Tokens {
    canvas: &'static str,
    sidebar: &'static str,
    nav_active: &'static str,
    surface: &'static str,
    surface_subtle: &'static str,
    surface_hover: &'static str,
    surface_focus: &'static str,
    token_well: &'static str,
    token_bg: &'static str,
    token_hover: &'static str,
    token_shadow: &'static str,
    token_punct_bg: &'static str,
    token_punct_hover: &'static str,
    card_shadow: &'static str,
    pill_shadow: &'static str,
    popup_shadow: &'static str,
    segment_track: &'static str,
    segment_active: &'static str,
    switch_off: &'static str,
    switch_off_hover: &'static str,
    slider_knob: &'static str,
    slider_shadow: &'static str,
    divider: &'static str,
    ink: &'static str,
    ink_secondary: &'static str,
    ink_muted: &'static str,
    accent: &'static str,
    accent_hover: &'static str,
    accent_ink: &'static str,
    accent_soft: &'static str,
    accent_soft_hover: &'static str,
    accent_ring: &'static str,
    on_accent: &'static str,
    success: &'static str,
    success_soft: &'static str,
    warning: &'static str,
    warning_soft: &'static str,
    error: &'static str,
    error_soft: &'static str,
    error_soft_hover: &'static str,
}

const LIGHT: Tokens = Tokens {
    canvas: "#f4f6f9",
    sidebar: "#eaeef4",
    nav_active: "#ffffff",
    surface: "#ffffff",
    surface_subtle: "#e8ecf2",
    surface_hover: "#dde3ec",
    surface_focus: "#e4e9f1",
    token_well: "#e8ecf2",
    token_bg: "#ffffff",
    token_hover: "#f4f6f9",
    token_shadow: "0 1px 2px alpha(#0f172a, 0.08)",
    token_punct_bg: "#d6dce6",
    token_punct_hover: "#cad2df",
    card_shadow: "0 1px 3px alpha(#0f172a, 0.05), 0 1px 2px alpha(#0f172a, 0.03)",
    pill_shadow: "0 1px 3px alpha(#0f172a, 0.08)",
    popup_shadow: "0 3px 8px alpha(#0f172a, 0.14), 0 1px 3px alpha(#0f172a, 0.06)",
    segment_track: "#e3e8ef",
    segment_active: "#ffffff",
    switch_off: "#707a8d",
    switch_off_hover: "#5d677a",
    slider_knob: "#ffffff",
    slider_shadow: "0 1px 4px alpha(#0f172a, 0.28)",
    divider: "alpha(#0f172a, 0.06)",
    ink: "#14181f",
    ink_secondary: "#49515e",
    ink_muted: "#535c6b",
    accent: "#0f766e",
    accent_hover: "#115e59",
    accent_ink: "#0f6b63",
    accent_soft: "alpha(#0f766e, 0.12)",
    accent_soft_hover: "alpha(#0f766e, 0.18)",
    accent_ring: "alpha(#0f766e, 0.32)",
    on_accent: "#ffffff",
    success: "#15803d",
    success_soft: "alpha(#15803d, 0.11)",
    warning: "#a16207",
    warning_soft: "alpha(#a16207, 0.12)",
    error: "#c81e1e",
    error_soft: "alpha(#c81e1e, 0.11)",
    error_soft_hover: "alpha(#c81e1e, 0.18)",
};

const DARK: Tokens = Tokens {
    canvas: "#14171c",
    sidebar: "#191d24",
    nav_active: "#262c37",
    surface: "#20252e",
    surface_subtle: "#2a303c",
    surface_hover: "#333a48",
    surface_focus: "#2e3645",
    token_well: "#161a21",
    token_bg: "#2a303c",
    token_hover: "#333a48",
    token_shadow: "none",
    token_punct_bg: "#20252e",
    token_punct_hover: "#2b313e",
    card_shadow: "none",
    pill_shadow: "none",
    popup_shadow: "0 3px 8px alpha(#000000, 0.22), 0 1px 3px alpha(#000000, 0.12)",
    segment_track: "#161a21",
    segment_active: "#2d3442",
    switch_off: "#758094",
    switch_off_hover: "#8591a6",
    slider_knob: "#f1f5f9",
    slider_shadow: "0 1px 4px alpha(#000000, 0.45)",
    divider: "alpha(#ffffff, 0.06)",
    ink: "#eef1f6",
    ink_secondary: "#b5bcc9",
    ink_muted: "#9ca6b5",
    accent: "#0f766e",
    accent_hover: "#118278",
    accent_ink: "#5eead4",
    accent_soft: "alpha(#14b8a6, 0.18)",
    accent_soft_hover: "alpha(#14b8a6, 0.26)",
    accent_ring: "alpha(#2dd4bf, 0.38)",
    on_accent: "#ffffff",
    success: "#34d399",
    success_soft: "alpha(#34d399, 0.16)",
    warning: "#fbbf24",
    warning_soft: "alpha(#fbbf24, 0.16)",
    error: "#fca5a5",
    error_soft: "alpha(#f87171, 0.16)",
    error_soft_hover: "alpha(#f87171, 0.24)",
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
    border: none;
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
    border: none;
    background-color: {nav_active};
    color: {ink};
    box-shadow: {pill_shadow};
}}
.bg-card {{
    background-color: {surface};
    border: none;
    box-shadow: {card_shadow};
}}
.bg-card-subtle {{
    background-color: {surface_subtle};
    border: none;
    box-shadow: none;
}}
.bg-about-icon {{
    background-color: {accent_soft};
    border-radius: 18px;
    padding: 12px;
}}
.bg-featured-chip {{
    background-color: {accent_soft};
    color: {accent_ink};
    border-radius: 999px;
    padding: 2px 8px;
    font-size: 12px;
    font-weight: 700;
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
    border: none;
    color: {error};
}}
.bg-banner-ok {{
    background-color: {success_soft};
    border: none;
    color: {success};
}}
.bg-popup-card {{
    background-color: {surface};
    color: {ink};
    border: none;
    box-shadow: {popup_shadow};
}}
.bg-popup-card.drag-over {{
    background-color: {surface_focus};
    box-shadow: {popup_shadow}, inset 0 0 0 2px {accent_ring};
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
    border: none;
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
    border: none;
    box-shadow: none;
    background-color: {error_soft};
    color: {error};
}}
button.bg-btn-danger:hover:not(:disabled) {{
    background-image: none;
    background-color: {error_soft_hover};
}}
.bg-segmented {{
    background-color: {segment_track};
    border: none;
    box-shadow: none;
}}
.bg-segmented > button,
.bg-segmented button {{
    background-image: none;
    border: none;
    border-width: 0;
    border-color: transparent;
    outline: none;
    box-shadow: none;
    background-color: transparent;
    color: {ink_secondary};
}}
.bg-segmented > button:hover,
.bg-segmented button:hover {{
    background-image: none;
    box-shadow: none;
    color: {ink};
}}
.bg-segmented > button.is-active,
.bg-segmented button.is-active {{
    background-image: none;
    border: none;
    border-width: 0;
    border-color: transparent;
    background-color: {segment_active};
    color: {ink};
    box-shadow: {pill_shadow};
}}
button.bg-mode-card {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: {surface_subtle};
    color: {ink};
}}
button.bg-mode-card:hover {{
    background-image: none;
    background-color: {surface_hover};
}}
button.bg-mode-card.is-active {{
    background-image: none;
    background-color: {accent_soft};
    color: {accent_ink};
    box-shadow: {pill_shadow};
}}
button.bg-pet-tile {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: {surface_subtle};
    color: {ink};
}}
button.bg-pet-tile:hover {{
    background-image: none;
    background-color: {surface_hover};
}}
button.bg-pet-tile.is-selected {{
    background-image: none;
    background-color: {accent_soft};
    color: {ink};
    box-shadow: {pill_shadow};
}}
.bg-pet-check {{
    background-color: {accent};
    color: {on_accent};
}}
.bg-pet-kind-badge {{
    background-color: {surface};
    color: {ink_secondary};
}}
button.bg-option-card {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: {surface_subtle};
    color: {ink};
}}
button.bg-option-card:hover {{
    background-image: none;
    background-color: {surface_hover};
}}
button.bg-option-card.is-active {{
    background-image: none;
    background-color: {accent_soft};
    color: {ink};
    box-shadow: {pill_shadow};
}}
button.bg-toggle-chip {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: {surface_subtle};
    color: {ink_secondary};
}}
button.bg-toggle-chip:hover {{
    background-image: none;
    background-color: {surface_hover};
    color: {ink};
}}
button.bg-toggle-chip.is-active {{
    background-image: none;
    background-color: {accent_soft};
    color: {accent_ink};
    box-shadow: none;
}}
.bg-threshold-chip {{
    background-color: {surface_subtle};
    color: {ink};
}}
.bg-threshold-chip button {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: transparent;
    color: {ink_muted};
}}
.bg-threshold-chip button:hover {{
    background-color: {surface_hover};
    color: {ink};
}}
.bg-status-dot.is-ok {{ background-color: {success}; }}
.bg-status-dot.is-warn {{ background-color: {warning}; }}
.bg-status-dot.is-err {{ background-color: {error}; }}
.bg-status-dot.is-muted {{ background-color: {ink_muted}; }}
.bg-stage-canvas {{
    background-color: {surface_subtle};
    border: none;
}}
.bg-bubble-preview {{
    background-color: {surface_subtle};
    color: {ink};
}}
button.bg-bubble-preview {{
    background-image: none;
    border: none;
    background-color: {surface};
    color: {ink};
    box-shadow: {pill_shadow};
}}
button.bg-bubble-preview:hover {{
    background-image: none;
    background-color: {nav_active};
}}
.bg-portrait-slot {{
    background-color: {surface_subtle};
    color: {ink};
    border: none;
}}
.bg-portrait-slot:hover {{
    background-color: {surface_hover};
}}
.bg-portrait-slot.is-previewing {{
    background-color: {accent_soft};
    box-shadow: {pill_shadow};
}}
.bg-portrait-slot.drag-over {{
    background-color: {surface_focus};
    box-shadow: {pill_shadow};
}}
.bg-subview-bar {{
    background-color: {canvas};
    border: none;
}}
button.bg-quota-row {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: {surface_subtle};
    color: {ink};
}}
button.bg-quota-row:hover {{
    background-image: none;
    background-color: {surface_hover};
}}
button.bg-quota-row.is-active {{
    background-image: none;
    background-color: {accent_soft};
    box-shadow: {pill_shadow};
}}
.bg-bot-pill {{
    background-color: {surface_subtle};
    color: {ink};
}}
window.bg-settings-window expander > title {{
    border-radius: 8px;
    padding: 4px 8px;
    color: {ink_secondary};
}}
window.bg-settings-window expander > title:hover {{
    background-color: {surface_hover};
    color: {ink};
}}
window.bg-settings-window flowboxchild {{
    background: transparent;
    border: none;
    box-shadow: none;
    padding: 0;
}}
window.bg-settings-window flowboxchild:selected {{
    background: transparent;
}}
button.bg-chip {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: {surface_subtle};
    color: {ink};
}}
scrolledwindow.bg-token-scroll {{
    background-color: {token_well};
    border: none;
    box-shadow: none;
}}
wrapbox.bg-token-flow {{
    background-color: transparent;
}}
button.bg-token {{
    background-image: none;
    border: none;
    box-shadow: {token_shadow};
    background-color: {token_bg};
    color: {ink};
}}
button.bg-token:hover {{
    background-image: none;
    background-color: {token_hover};
}}
button.bg-token.is-punct {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: {token_punct_bg};
    color: {ink_secondary};
}}
button.bg-token.is-punct:hover {{
    background-image: none;
    background-color: {token_punct_hover};
    color: {ink};
}}
button.bg-token.is-selected,
button.bg-token.is-punct.is-selected {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: {accent};
    color: {on_accent};
}}
button.bg-token.is-selected:hover,
button.bg-token.is-punct.is-selected:hover {{
    background-image: none;
    background-color: {accent_hover};
    color: {on_accent};
}}
button.bg-chip:hover:not(:disabled) {{
    background-image: none;
    background-color: {surface_hover};
}}
button.bg-chip.is-selected {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: {accent_soft};
    color: {accent_ink};
}}
button.bg-chip.is-selected:hover {{
    background-image: none;
    background-color: {accent_soft_hover};
}}
.bg-route-pill {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: {surface_subtle};
    color: {ink};
}}
.bg-route-pill:hover {{
    background-image: none;
    background-color: {surface_hover};
}}
.bg-route-pill.is-bot {{
    background-color: {accent_soft};
    color: {accent_ink};
}}
entry.bg-entry,
.bg-entry {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: {surface_subtle};
    color: {ink};
    caret-color: {accent};
}}
entry.bg-entry:focus-within,
.bg-entry:focus-within {{
    background-color: {surface_focus};
    box-shadow: inset 0 0 0 2px {accent_ring};
}}
entry.bg-entry.is-error,
.bg-entry.is-error {{
    background-color: {error_soft};
    box-shadow: inset 0 0 0 2px {error};
}}
.bg-prompt-scroll {{
    background-color: {surface_subtle};
    border: none;
    box-shadow: none;
}}
.bg-prompt-scroll:focus-within {{
    background-color: {surface_focus};
    box-shadow: none;
}}
.bg-prompt-input,
.bg-prompt-input text {{
    background-color: transparent;
    color: {ink};
    caret-color: {accent};
}}
switch.bg-switch,
window.bg-settings-window switch {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: {switch_off};
}}
switch.bg-switch:hover,
window.bg-settings-window switch:hover {{
    background-color: {switch_off_hover};
}}
switch.bg-switch:checked,
window.bg-settings-window switch:checked {{
    background-color: {accent};
}}
switch.bg-switch:checked:hover,
window.bg-settings-window switch:checked:hover {{
    background-color: {accent_hover};
}}
switch.bg-switch > slider,
window.bg-settings-window switch > slider {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: #ffffff;
}}
window.bg-settings-window spinbutton {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: {surface_subtle};
    color: {ink};
}}
window.bg-settings-window spinbutton:focus-within {{
    background-color: {surface_focus};
    box-shadow: inset 0 0 0 2px {accent_ring};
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
window.bg-settings-window dropdown > button {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: {surface_subtle};
    color: {ink};
}}
window.bg-settings-window dropdown > button:hover,
window.bg-settings-window dropdown > button:checked {{
    background-image: none;
    background-color: {surface_hover};
}}
window.bg-settings-window button.bg-pet-picker {{
    background-image: none;
    border: none;
    box-shadow: none;
    background-color: {surface_subtle};
    color: {ink};
}}
window.bg-settings-window button.bg-pet-picker:hover {{
    background-image: none;
    background-color: {surface_hover};
}}
window.bg-settings-window dropdown popover > contents {{
    background-color: {surface};
    color: {ink};
    border: none;
    box-shadow: {popup_shadow};
}}
window.bg-settings-window dropdown popover listview > row:hover {{
    background-color: {surface_hover};
}}
window.bg-settings-window progressbar trough {{
    background-image: none;
    background-color: {segment_track};
    border: none;
}}
window.bg-settings-window progressbar progress {{
    background-image: none;
    background-color: {accent};
    border: none;
}}
window.bg-settings-window scale trough {{
    background-image: none;
    background-color: {segment_track};
    border: none;
    min-height: 5px;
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
    background-color: {slider_knob};
    border: none;
    box-shadow: {slider_shadow};
    min-width: 18px;
    min-height: 18px;
    border-radius: 999px;
}}
popover.bg-popover > contents {{
    background-color: {surface};
    color: {ink};
    border: none;
    box-shadow: {popup_shadow};
}}
window button:focus-visible,
window entry:focus-visible,
window switch:focus-visible,
window dropdown > button:focus-visible {{
    outline: 2px solid {accent};
    outline-offset: 2px;
}}
window button.bg-menu-row:focus-visible {{
    outline-offset: -2px;
}}
"#,
        canvas = t.canvas,
        sidebar = t.sidebar,
        nav_active = t.nav_active,
        surface = t.surface,
        surface_subtle = t.surface_subtle,
        surface_hover = t.surface_hover,
        surface_focus = t.surface_focus,
        token_well = t.token_well,
        token_bg = t.token_bg,
        token_hover = t.token_hover,
        token_shadow = t.token_shadow,
        token_punct_bg = t.token_punct_bg,
        token_punct_hover = t.token_punct_hover,
        card_shadow = t.card_shadow,
        pill_shadow = t.pill_shadow,
        popup_shadow = t.popup_shadow,
        segment_track = t.segment_track,
        segment_active = t.segment_active,
        switch_off = t.switch_off,
        switch_off_hover = t.switch_off_hover,
        slider_knob = t.slider_knob,
        slider_shadow = t.slider_shadow,
        divider = t.divider,
        ink = t.ink,
        ink_secondary = t.ink_secondary,
        ink_muted = t.ink_muted,
        accent = t.accent,
        accent_hover = t.accent_hover,
        accent_ink = t.accent_ink,
        accent_soft = t.accent_soft,
        accent_soft_hover = t.accent_soft_hover,
        accent_ring = t.accent_ring,
        on_accent = t.on_accent,
        success = t.success,
        success_soft = t.success_soft,
        warning = t.warning,
        warning_soft = t.warning_soft,
        error = t.error,
        error_soft = t.error_soft,
        error_soft_hover = t.error_soft_hover,
    )
}

pub fn shared_css() -> String {
    let base = r#"
window.bg-transparent-layer,
window.bg-transparent-layer > decoration {
    background: transparent;
    box-shadow: none;
    border: none;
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
    min-height: 36px;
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
    padding: 4px 12px;
    border-radius: 999px;
    font-size: 12px;
    font-weight: 400;
}
button.bg-chip.is-selected {
    font-weight: 700;
}
scrolledwindow.bg-token-scroll {
    border-radius: 10px;
}
wrapbox.bg-token-flow {
    padding: 8px;
}
button.bg-token {
    min-width: 0;
    min-height: 26px;
    padding: 4px 9px;
    border-radius: 6px;
    font-size: 14px;
    font-weight: 400;
    transition: background-color 100ms ease;
}
button.bg-token.is-punct {
    min-width: 22px;
    padding: 4px 4px;
}
button.bg-token.is-sentence {
    padding: 6px 10px;
}
button.bg-token.is-selected {
    font-weight: 400;
}
.bg-route-pill {
    min-height: 30px;
    padding: 3px 11px;
    border-radius: 999px;
    font-size: 12px;
    font-weight: 700;
}
entry.bg-entry,
.bg-entry {
    min-height: 36px;
    padding: 4px 12px;
    border-radius: 9px;
    font-size: 13px;
}
.bg-prompt-scroll {
    border-radius: 10px;
    padding: 8px 12px;
}
.bg-prompt-input {
    font-size: 14px;
}
switch.bg-switch,
window.bg-settings-window switch {
    min-width: 42px;
    min-height: 22px;
    padding: 2px;
    border-radius: 999px;
    transition: background-color 140ms ease;
}
switch.bg-switch > slider,
window.bg-settings-window switch > slider {
    min-width: 18px;
    min-height: 18px;
    margin: 0;
    border-radius: 999px;
}
button.bg-mode-card {
    border-radius: 12px;
    padding: 10px 10px 9px 10px;
    font-size: 13px;
    font-weight: 700;
    transition: background-color 120ms ease;
}
button.bg-pet-tile {
    border-radius: 12px;
    padding: 10px 8px 9px 8px;
    font-size: 12px;
    font-weight: 400;
    transition: background-color 120ms ease;
}
button.bg-pet-tile.is-selected {
    font-weight: 700;
}
.bg-pet-check {
    min-width: 20px;
    min-height: 20px;
    border-radius: 999px;
    padding: 2px;
}
.bg-pet-kind-badge {
    border-radius: 999px;
    padding: 1px 7px;
    font-size: 12px;
    font-weight: 400;
}
button.bg-option-card {
    border-radius: 10px;
    padding: 10px 12px;
    transition: background-color 120ms ease;
}
button.bg-toggle-chip {
    min-height: 30px;
    padding: 4px 11px;
    border-radius: 999px;
    font-size: 12px;
    font-weight: 400;
    transition: background-color 120ms ease;
}
button.bg-toggle-chip.is-active {
    font-weight: 700;
}
.bg-threshold-chip {
    min-height: 30px;
    padding: 2px 4px 2px 10px;
    border-radius: 999px;
    font-size: 12px;
    font-weight: 700;
}
.bg-threshold-chip button {
    min-width: 24px;
    min-height: 24px;
    padding: 0;
    border-radius: 999px;
}
.bg-status-dot {
    min-width: 7px;
    min-height: 7px;
    border-radius: 999px;
}
.bg-stage-canvas {
    border-radius: 12px;
    padding: 12px;
}
.bg-bubble-preview {
    border-radius: 12px;
    padding: 10px 14px;
    font-size: 13px;
}
.bg-portrait-slot {
    border-radius: 12px;
    padding: 8px;
    transition: background-color 120ms ease;
}
.bg-subview-bar {
    padding: 16px 28px 8px 28px;
}
button.bg-quota-row {
    border-radius: 10px;
    padding: 8px 12px;
    transition: background-color 120ms ease;
}
.bg-bot-pill {
    border-radius: 999px;
    padding: 3px 10px;
    font-size: 12px;
    font-weight: 400;
}
window.bg-settings-window spinbutton {
    min-height: 36px;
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
window.bg-settings-window dropdown > button {
    min-height: 36px;
    padding: 4px 12px;
    border-radius: 9px;
    font-size: 13px;
    font-weight: 400;
    transition: background-color 120ms ease;
}
window.bg-settings-window button.bg-pet-picker {
    min-height: 36px;
    padding: 4px 12px;
    border-radius: 9px;
    font-size: 13px;
    font-weight: 400;
    transition: background-color 120ms ease;
}
window.bg-settings-window dropdown popover > contents {
    border-radius: 12px;
    padding: 6px;
}
window.bg-settings-window dropdown popover listview > row {
    border-radius: 8px;
    padding: 6px 10px;
}
window.bg-settings-window progressbar trough {
    min-height: 6px;
    border-radius: 999px;
}
window.bg-settings-window progressbar progress {
    min-height: 6px;
    border-radius: 999px;
}
.bg-row {
    min-height: 40px;
}
popover.bg-popover > contents {
    border-radius: 12px;
    padding: 6px;
}
button.bg-menu-row {
    min-height: 36px;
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
        for (name, t, soft_rgb, soft_alpha, err_rgb, err_alpha) in [
            (
                "light",
                LIGHT,
                parse_hex("#0f766e"),
                0.12,
                parse_hex("#c81e1e"),
                0.11,
            ),
            (
                "dark",
                DARK,
                parse_hex("#14b8a6"),
                0.18,
                parse_hex("#f87171"),
                0.16,
            ),
        ] {
            let surface = parse_hex(t.surface);
            let subtle = parse_hex(t.surface_subtle);
            let accent = parse_hex(t.accent);
            let accent_hover = parse_hex(t.accent_hover);
            let on_accent = parse_hex(t.on_accent);
            let accent_ink = parse_hex(t.accent_ink);
            let soft_on_surface = blend(soft_rgb, surface, soft_alpha);
            let err_on_surface = blend(err_rgb, surface, err_alpha);
            for (pair, ratio) in [
                ("ink/surface", contrast(parse_hex(t.ink), surface)),
                ("ink/subtle", contrast(parse_hex(t.ink), subtle)),
                (
                    "ink/token_bg",
                    contrast(parse_hex(t.ink), parse_hex(t.token_bg)),
                ),
                (
                    "ink_secondary/token_punct_bg",
                    contrast(parse_hex(t.ink_secondary), parse_hex(t.token_punct_bg)),
                ),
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
                (
                    "error/error_soft",
                    contrast(parse_hex(t.error), err_on_surface),
                ),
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
    fn css_uses_two_font_weights_borderless_surfaces_and_no_sub_12px_text() {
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
        assert!(
            !css.contains("border: 1px solid") && !css.contains("border: 2px solid"),
            "avoid wireframe borders; use solid tonal surfaces instead"
        );
        assert!(
            css.contains("dropdown > button"),
            "DropDown buttons must also override Adwaita wireframe borders"
        );
    }
}

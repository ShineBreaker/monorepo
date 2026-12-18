#!/usr/bin/env python3
"""Single-source theme generator driven by spec/tokens.toml.

Generates:
  1. Static GTK3 & GTK4 stylesheets:
     - packages/nosd-gtk-theme/nosd/gtk-3.0/{gtk,gtk-dark}.css
     - packages/nosd-gtk-theme/nosd-dark/gtk-3.0/{gtk,gtk-dark}.css
     - packages/nosd-gtk-theme/nosd/gtk-4.0/{gtk,gtk-dark}.css
     - packages/nosd-gtk-theme/nosd-dark/gtk-4.0/{gtk,gtk-dark}.css
  2. Dynamic shell GTK palette/variable templates:
     - packages/nosdshell/Assets/Templates/gtk3.css
     - packages/nosdshell/Assets/Templates/gtk4.css
  3. Unified Kvantum SVG + kvconfig (template + static light/dark):
     - packages/nosdshell/Assets/Templates/kvantum-nosd.{svg,kvconfig}
     - packages/nosdshell/Assets/Templates/kvantum-nosd-dark.{svg,kvconfig}
     - packages/nosd-kvantum-theme/nosd/nosd.{svg,kvconfig}
     - packages/nosd-kvantum-theme/nosd/nosdDark.{svg,kvconfig}

Usage:
  python3 tools/gen-themes.py           # write generated files
  python3 tools/gen-themes.py --check   # exit non-zero on any drift
"""

from __future__ import annotations

import argparse
import copy
import re
import sys
import tomllib
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TOKENS_PATH = ROOT / "spec" / "tokens.toml"
GTK_SRC_DIR = ROOT / "tools" / "theme-src" / "gtk"
GTK_PKG_DIR = ROOT / "packages" / "nosd-gtk-theme"
KV_SRC_DIR = ROOT / "tools" / "theme-src" / "kvantum"
KV_PKG_DIR = ROOT / "packages" / "nosd-kvantum-theme"
TEMPLATES_DIR = ROOT / "packages" / "nosdshell" / "Assets" / "Templates"

SVG_NS = "http://www.w3.org/2000/svg"
XLINK_NS = "http://www.w3.org/1999/xlink"
ET.register_namespace("", SVG_NS)
ET.register_namespace("xlink", XLINK_NS)


def load_tokens() -> dict:
    return tomllib.loads(TOKENS_PATH.read_text(encoding="utf-8"))


def css_substitutions(tokens: dict, gtk_ver: int) -> dict[str, str]:
    sc = tokens["spacing"]["semantic"]
    sm = tokens["spacing"]["micro"]
    rad = tokens["radius"]
    brd = tokens["border"]
    ct = tokens["controls"]
    mot = tokens["motion"]
    hair = int(sm["hairline"])

    if gtk_ver == 3:
        # GTK3 uses content-box sizing; subtract vertical border + padding.
        btn_pad_v = 2
        btn_flat_pad_v = 2
        btn_inner_h = int(ct["button_height"]) - 2 * hair - 2 * btn_pad_v
        field_inner_h = int(ct["field_height"]) - 2 * hair
        check_inner = int(ct["check_size"]) - 2 * hair
        ctrl_border = f"{hair}px solid transparent"
        focus_inset_shadow = "none"
        error_inset_shadow = "none"
        warn_inset_shadow = "none"
    else:
        # GTK4 keeps borderless 32px boxes and draws focus borders via inset box-shadow.
        btn_pad_v = 0
        btn_flat_pad_v = 0
        btn_inner_h = int(ct["button_height"])
        field_inner_h = int(ct["field_height"])
        check_inner = int(ct["check_size"])
        ctrl_border = "none"
        focus_inset_shadow = f"inset 0 0 0 {hair}px @accent_bg_color"
        error_inset_shadow = f"inset 0 0 0 {hair}px @error_bg_color"
        warn_inset_shadow = f"inset 0 0 0 {hair}px @warning_bg_color"

    return {
        "HAIRLINE": str(hair),
        "CTRL_BORDER": ctrl_border,
        "FOCUS_INSET_SHADOW": focus_inset_shadow,
        "ERROR_INSET_SHADOW": error_inset_shadow,
        "WARN_INSET_SHADOW": warn_inset_shadow,
        "MICRO": str(sm["micro"]),
        "GAP_ATOMIC": str(sc["gap_atomic"]),
        "GAP_CONTROL": str(sc["gap_control"]),
        "PAD_COMPACT": str(sc["pad_compact"]),
        "GAP_ROW": str(sc["gap_row"]),
        "PAD_CONTROL": str(sc["pad_control"]),
        "GAP_GROUP": str(sc["gap_group"]),
        "PAD_PANEL": str(sc["pad_panel"]),
        "GAP_SECTION": str(sc["gap_section"]),
        "PAD_DIALOG": str(sc["pad_dialog"]),
        "GAP_MODULE": str(sc["gap_module"]),
        "SPACE1": str(tokens["spacing"]["scale"]["space1"]),
        "RADIUS_NONE": str(rad["radiusNone"]),
        "RADIUS_MICRO": str(rad["radiusMicro"]),
        "RADIUS_ROW": str(rad["radiusRow"]),
        "RADIUS_ITEM": str(rad["radiusItem"]),
        "RADIUS_POPUP": str(rad["radiusPopup"]),
        "RADIUS_WINDOW": str(rad["radiusWindow"]),
        "BUTTON_RADIUS": str(ct["button_radius"]),
        "SWITCH_RADIUS": str(int(ct["switch_height"]) // 2),
        "FOCUS_W": str(brd["focus_width"]),
        "FOCUS_OFFSET": str(brd["focus_offset"]),
        "BASE_WIDGET_SIZE": str(ct["base_widget_size"]),
        "FIELD_HEIGHT": str(ct["field_height"]),
        "FIELD_INNER_H": str(field_inner_h),
        "BTN_INNER_H": str(btn_inner_h),
        "BTN_PAD_V": str(btn_pad_v),
        "BTN_FLAT_PAD_V": str(btn_flat_pad_v),
        "ROW_H": str(ct["row_height"]),
        "HEAD_HEIGHT": str(ct["head_height"]),
        "SWITCH_W": str(ct["switch_width"]),
        "SWITCH_H": str(ct["switch_height"]),
        "SWITCH_KNOB": str(ct["switch_knob"]),
        "SWITCH_INSET": str((int(ct["switch_height"]) - int(ct["switch_knob"])) // 2),
        "SLIDER_GROOVE": str(ct["slider_groove"]),
        "SLIDER_KNOB": str(ct["slider_knob"]),
        "CHECK_BOX": str(ct["check_size"]),
        "CHECK_INNER": str(check_inner),
        "SCROLL_W": str(ct["scroll_width"]),
        "SCROLL_THUMB": str(int(ct["scroll_width"]) // 2),
        "DUR_SNAP": str(mot["dur_snap_ms"]),
        "DUR_POINTER": str(mot["pointer_ms"]),
        "CURVE_SWIFT": str(mot["curve_swift"]),
    }


def apply_subs(template: str, subs: dict[str, str]) -> str:
    out = template
    for key, val in subs.items():
        out = out.replace(f"{{{{{key}}}}}", val)
    return out


def gtk_root_vars(tokens: dict, template_mode: bool) -> str:
    rad = tokens["radius"]
    if template_mode:
        acc_c = "{{colors.primary.default.hex}}"
        acc_bg = "{{colors.primary.default.hex}}"
        acc_fg = "{{colors.on_primary.default.hex}}"
        dest_bg = "{{colors.error.default.hex}}"
        dest_fg = "{{colors.on_error.default.hex}}"
        err_bg = "{{colors.error.default.hex}}"
        err_fg = "{{colors.on_error.default.hex}}"
        win_bg = "{{colors.surface.default.hex}}"
        win_fg = "{{colors.on_surface.default.hex}}"
        view_bg = "{{colors.surface.default.hex}}"
        view_fg = "{{colors.on_surface.default.hex}}"
        hb_bg = "{{colors.surface.default.hex}}"
        hb_fg = "{{colors.on_surface.default.hex}}"
        pop_bg = "{{colors.surface_container.default.hex}}"
        pop_fg = "{{colors.on_surface.default.hex}}"
        card_bg = "{{colors.surface_container.default.hex}}"
        card_fg = "{{colors.on_surface.default.hex}}"
        dlg_bg = "{{colors.surface.default.hex}}"
        dlg_fg = "{{colors.on_surface.default.hex}}"
        ov_bg = "{{colors.surface_container.default.hex}}"
        ov_fg = "{{colors.on_surface.default.hex}}"
        sb_bg = "{{colors.surface_container.default.hex}}"
        sb_fg = "{{colors.on_surface.default.hex}}"
        ssb_bg = "{{colors.surface.default.hex}}"
        ssb_fg = "{{colors.on_surface.default.hex}}"
        warn_bg = "@warning_bg_color"
        warn_fg = "@warning_fg_color"
        succ_bg = "@success_bg_color"
        succ_fg = "@success_fg_color"
    else:
        acc_c = "@accent_color"
        acc_bg = "@accent_bg_color"
        acc_fg = "@accent_fg_color"
        dest_bg = "@destructive_bg_color"
        dest_fg = "@destructive_fg_color"
        err_bg = "@error_bg_color"
        err_fg = "@error_fg_color"
        win_bg = "@window_bg_color"
        win_fg = "@window_fg_color"
        view_bg = "@view_bg_color"
        view_fg = "@view_fg_color"
        hb_bg = "@headerbar_bg_color"
        hb_fg = "@headerbar_fg_color"
        pop_bg = "@popover_bg_color"
        pop_fg = "@popover_fg_color"
        card_bg = "@card_bg_color"
        card_fg = "@card_fg_color"
        dlg_bg = "@dialog_bg_color"
        dlg_fg = "@dialog_fg_color"
        ov_bg = "@overview_bg_color"
        ov_fg = "@overview_fg_color"
        sb_bg = "@sidebar_bg_color"
        sb_fg = "@sidebar_fg_color"
        ssb_bg = "@secondary_sidebar_bg_color"
        ssb_fg = "@secondary_sidebar_fg_color"
        warn_bg = "@warning_bg_color"
        warn_fg = "@warning_fg_color"
        succ_bg = "@success_bg_color"
        succ_fg = "@success_fg_color"

    return "\n".join([
        ":root {",
        f"  --accent-color: {acc_c};",
        f"  --accent-bg-color: {acc_bg};",
        f"  --accent-fg-color: {acc_fg};",
        f"  --destructive-color: {dest_bg};",
        f"  --destructive-bg-color: {dest_bg};",
        f"  --destructive-fg-color: {dest_fg};",
        f"  --error-color: {err_bg};",
        f"  --error-bg-color: {err_bg};",
        f"  --error-fg-color: {err_fg};",
        f"  --warning-color: {warn_bg};",
        f"  --warning-bg-color: {warn_bg};",
        f"  --warning-fg-color: {warn_fg};",
        f"  --success-color: {succ_bg};",
        f"  --success-bg-color: {succ_bg};",
        f"  --success-fg-color: {succ_fg};",
        f"  --window-bg-color: {win_bg};",
        f"  --window-fg-color: {win_fg};",
        f"  --view-bg-color: {view_bg};",
        f"  --view-fg-color: {view_fg};",
        f"  --headerbar-bg-color: {hb_bg};",
        f"  --headerbar-fg-color: {hb_fg};",
        "  --headerbar-backdrop-color: @headerbar_backdrop_color;",
        "  --headerbar-border-color: @headerbar_border_color;",
        "  --headerbar-shade-color: @shadow_color;",
        "  --headerbar-darker-shade-color: @shadow_color;",
        f"  --popover-bg-color: {pop_bg};",
        f"  --popover-fg-color: {pop_fg};",
        "  --popover-shade-color: @shadow_color;",
        f"  --card-bg-color: {card_bg};",
        f"  --card-fg-color: {card_fg};",
        "  --card-shade-color: @shadow_color;",
        f"  --dialog-bg-color: {dlg_bg};",
        f"  --dialog-fg-color: {dlg_fg};",
        f"  --overview-bg-color: {ov_bg};",
        f"  --overview-fg-color: {ov_fg};",
        f"  --sidebar-bg-color: {sb_bg};",
        f"  --sidebar-fg-color: {sb_fg};",
        "  --sidebar-backdrop-color: @sidebar_backdrop_color;",
        "  --sidebar-border-color: @sidebar_border_color;",
        "  --sidebar-shade-color: @shadow_color;",
        f"  --secondary-sidebar-bg-color: {ssb_bg};",
        f"  --secondary-sidebar-fg-color: {ssb_fg};",
        "  --secondary-sidebar-backdrop-color: @sidebar_backdrop_color;",
        "  --secondary-sidebar-border-color: @sidebar_border_color;",
        "  --secondary-sidebar-shade-color: @shadow_color;",
        f"  --thumbnail-bg-color: {card_bg};",
        f"  --thumbnail-fg-color: {card_fg};",
        "  --shade-color: @shadow_color;",
        "  --scrollbar-outline-color: @separator_color;",
        f"  --window-radius: {rad['radiusWindow']}px;",
        f"  --border-radius: {rad['radiusItem']}px;",
        "  --focus-border-color: alpha(@accent_bg_color, 0.85);",
        "  --border-color: @borders;",
        "  --separator-color: @separator_color;",
        "}",
    ])


def gtk_palette_defines(tokens: dict, mode: str | None, gtk_ver: int) -> str:
    """Emit @define-color header. mode='dark'|'light' for static, None for template."""
    ov = tokens["overlay"]
    st = tokens["color"]["static"]
    is_template = mode is None

    if is_template:
        primary = "{{colors.primary.default.hex}}"
        on_primary = "{{colors.on_primary.default.hex}}"
        tertiary = "{{colors.tertiary.default.hex}}"
        error = "{{colors.error.default.hex}}"
        on_error = "{{colors.on_error.default.hex}}"
        surface = "{{colors.surface.default.hex}}"
        on_surface = "{{colors.on_surface.default.hex}}"
        surface_container = "{{colors.surface_container.default.hex}}"
        on_surface_variant = "{{colors.on_surface_variant.default.hex}}"
        outline = "{{colors.outline.default.hex}}"
        # Templates follow active dark/light scheme; warning/positive keep static hexes.
        warning = tokens["color"]["dark"]["warning"]
        positive = tokens["color"]["dark"]["positive"]
        positive_fg = "@window_fg_color"
        border_shell_expr = "alpha(@view_fg_color, 0.10)"
    else:
        pal = tokens["color"][mode]
        primary = pal["primary"]
        on_primary = pal["on_primary"]
        tertiary = pal["tertiary"]
        error = pal["error"]
        on_error = pal["on_error"]
        surface = pal["surface"]
        on_surface = pal["on_surface"]
        surface_container = pal["surface_container"]
        on_surface_variant = pal["on_surface_variant"]
        outline = pal["outline"]
        warning = pal["warning"]
        positive = pal["positive"]
        positive_fg = "@_static_white" if mode == "light" else "@_static_black"
        border_alpha = "0.10" if mode == "dark" else "0.08"
        border_shell_expr = f"alpha(@view_fg_color, {border_alpha})"

    lines = [
        f"/* Generated by tools/gen-themes.py from spec/tokens.toml — DO NOT EDIT BY HAND */",
        "",
        f"@define-color _static_white {st['knob_fill']};",
        f"@define-color _static_black {tokens['color']['dark']['shadow']};",
        "",
        f"@define-color accent_color {primary};",
        f"@define-color accent_bg_color {primary};",
        f"@define-color accent_fg_color {on_primary};",
        "@define-color active_color @accent_bg_color;",
        "",
        f"@define-color destructive_bg_color {error};",
        f"@define-color destructive_fg_color {on_error};",
        "@define-color destructive_color @destructive_bg_color;",
        f"@define-color error_bg_color {error};",
        f"@define-color error_fg_color {on_error};",
        "@define-color error_color @error_bg_color;",
        f"@define-color warning_bg_color {warning};",
        "@define-color warning_fg_color @_static_white;",
        "@define-color warning_color @warning_bg_color;",
        f"@define-color success_bg_color {positive};",
        f"@define-color success_fg_color {positive_fg};",
        "@define-color success_color @success_bg_color;",
        "",
        "@define-color link_color @accent_color;",
        f"@define-color link_visited_color {tertiary};",
        "",
        f"@define-color window_bg_color {surface};",
        f"@define-color window_fg_color {on_surface};",
        f"@define-color view_bg_color {surface};",
        f"@define-color view_fg_color {on_surface};",
        f"@define-color headerbar_bg_color {surface};",
        f"@define-color headerbar_fg_color {on_surface};",
        "@define-color headerbar_backdrop_color @window_bg_color;",
        "@define-color headerbar_border_color @borders;",
        f"@define-color popover_bg_color {surface_container};",
        "@define-color popover_fg_color @view_fg_color;",
        f"@define-color card_bg_color {surface_container};",
        "@define-color card_fg_color @view_fg_color;",
        f"@define-color dialog_bg_color {surface};",
        "@define-color dialog_fg_color @view_fg_color;",
        f"@define-color overview_bg_color {surface_container};",
        "@define-color overview_fg_color @view_fg_color;",
        f"@define-color sidebar_bg_color {surface_container};",
        "@define-color sidebar_fg_color @view_fg_color;",
        "@define-color sidebar_backdrop_color @window_bg_color;",
        "@define-color sidebar_border_color @borders;",
        f"@define-color secondary_sidebar_bg_color {surface};",
        "@define-color secondary_sidebar_fg_color @view_fg_color;",
        "",
        f"@define-color borders {outline};",
        "@define-color unfocused_borders @borders;",
        f"@define-color border_shell {border_shell_expr};",
        f"@define-color separator_color alpha(@view_fg_color, {st['separator_alpha']});",
        f"@define-color top_highlight alpha(@_static_white, {st['top_highlight_alpha']});",
        f"@define-color on_surface_variant {on_surface_variant};",
        "@define-color placeholder_text_color @on_surface_variant;",
        "",
        "@define-color slider_knob_color @_static_white;",
        f"@define-color slider_knob_border alpha(@_static_black, {st['knob_border_alpha']});",
        "@define-color switch_knob_color @_static_white;",
        "@define-color scrim_color alpha(@_static_black, 0.50);",
        "@define-color shadow_color alpha(@_static_black, 0.30);",
        "",
        "/* Overlay ladder: alpha(@view_fg_color, level) (DESIGN §1.3 / §8.1) */",
        f"@define-color idle_color alpha(@view_fg_color, {ov['idle']});",
        f"@define-color subtle_color alpha(@view_fg_color, {ov['subtle']});",
        f"@define-color hover_color alpha(@view_fg_color, {ov['hover']});",
        f"@define-color field_color alpha(@view_fg_color, {ov['field']});",
        f"@define-color strong_color alpha(@view_fg_color, {ov['strong']});",
        f"@define-color indicator_color alpha(@view_fg_color, {ov['indicator']});",
        f"@define-color checked_color alpha(@view_fg_color, {ov['checked']});",
        f"@define-color press_color alpha(@view_fg_color, {ov['press']});",
        "",
        f"@define-color disabled_fg_color alpha(@view_fg_color, {st['disabled_alpha']});",
        "@define-color insensitive_fg_color @disabled_fg_color;",
        "@define-color insensitive_bg_color @idle_color;",
        "@define-color insensitive_base_color @idle_color;",
        "",
        "/* Compatibility aliases for GTK3 widgets & probes */",
        "@define-color theme_fg_color @window_fg_color;",
        "@define-color theme_text_color @view_fg_color;",
        "@define-color theme_bg_color @window_bg_color;",
        "@define-color theme_base_color @view_bg_color;",
        "@define-color theme_selected_bg_color @accent_bg_color;",
        "@define-color theme_selected_fg_color @accent_fg_color;",
        "@define-color theme_unfocused_fg_color @window_fg_color;",
        "@define-color theme_unfocused_text_color @view_fg_color;",
        "@define-color theme_unfocused_bg_color @window_bg_color;",
        "@define-color theme_unfocused_base_color @view_bg_color;",
        "@define-color theme_unfocused_selected_bg_color @accent_bg_color;",
        "@define-color theme_unfocused_selected_fg_color @accent_fg_color;",
        "@define-color fg_color @window_fg_color;",
        "@define-color text_color @view_fg_color;",
        "@define-color bg_color @window_bg_color;",
        "@define-color base_color @view_bg_color;",
        "@define-color selected_bg_color @accent_bg_color;",
        "@define-color selected_fg_color @accent_fg_color;",
        "@define-color content_view_bg @view_bg_color;",
    ]
    if gtk_ver == 4:
        lines.append("")
        lines.append(gtk_root_vars(tokens, template_mode=is_template))
    return "\n".join(lines) + "\n"


def render_static_gtk(tokens: dict, mode: str, gtk_ver: int) -> str:
    common = (GTK_SRC_DIR / "common.css.tpl").read_text(encoding="utf-8")
    delta = (GTK_SRC_DIR / f"gtk{gtk_ver}.css.tpl").read_text(encoding="utf-8")
    subs = css_substitutions(tokens, gtk_ver)
    header = gtk_palette_defines(tokens, mode=mode, gtk_ver=gtk_ver)
    return header + "\n" + apply_subs(common, subs) + "\n" + apply_subs(delta, subs)


def render_template_gtk(tokens: dict, gtk_ver: int) -> str:
    return gtk_palette_defines(tokens, mode=None, gtk_ver=gtk_ver)


# =====================================================================
# Kvantum SVG DOM + kvconfig generator
# =====================================================================


def _parse_color_to_rgb(spec: str) -> tuple[int, int, int, float]:
    s = spec.strip()
    if s.startswith("#"):
        h = s[1:]
        if len(h) == 6:
            return int(h[0:2], 16), int(h[2:4], 16), int(h[4:6], 16), 1.0
        if len(h) == 8:
            # rgba hex (#RRGGBBAA) as used in Qt/kvconfig when alpha suffix is appended
            return int(h[0:2], 16), int(h[2:4], 16), int(h[4:6], 16), int(h[6:8], 16) / 255.0
    m = re.match(r"rgba?\(\s*([0-9.]+)\s*,\s*([0-9.]+)\s*,\s*([0-9.]+)(?:\s*,\s*([0-9.]+))?\s*\)", s)
    if m:
        return int(float(m.group(1))), int(float(m.group(2))), int(float(m.group(3))), (
            float(m.group(4)) if m.group(4) is not None else 1.0
        )
    raise ValueError(f"Unsupported color format: {spec!r}")


def blend_over_hex(fg_spec: str, bg_hex: str, alpha_override: float | None = None) -> str:
    fr, fg, fb, fa = _parse_color_to_rgb(fg_spec)
    br, bg, bb, _ = _parse_color_to_rgb(bg_hex)
    a = alpha_override if alpha_override is not None else fa
    r = round(fr * a + br * (1.0 - a))
    g = round(fg * a + bg * (1.0 - a))
    b = round(fb * a + bb * (1.0 - a))
    return f"#{r:02x}{g:02x}{b:02x}"


def kv_color_ctx(tokens: dict, mode: str | None, dark_variant: bool) -> dict[str, str]:
    ov = tokens["overlay"]
    st = tokens["color"]["static"]
    dis_hex = f"{round(float(st['disabled_alpha']) * 255):02x}"
    border_alpha = "0.10" if dark_variant else "0.08"

    if mode is None:
        return {
            "surface": "{{colors.surface.default.hex}}",
            "surface_container": "{{colors.surface_container.default.hex}}",
            "on_surface": "{{colors.on_surface.default.hex}}",
            "on_surface_variant": "{{colors.on_surface_variant.default.hex}}",
            "primary": "{{colors.primary.default.hex}}",
            "on_primary": "{{colors.on_primary.default.hex}}",
            "tertiary": "{{colors.tertiary.default.hex}}",
            "error": "{{colors.error.default.hex}}",
            "outline": "{{colors.outline.default.hex}}",
            "outline_variant": "{{colors.outline_variant.default.hex}}",
            "shadow": "{{colors.shadow.default.hex}}",
            "overlay_idle": "{{colors.overlay_idle.default.hex}}",
            "overlay_subtle": "{{colors.overlay_subtle.default.hex}}",
            "overlay_hover": "{{colors.overlay_hover.default.hex}}",
            "overlay_field": "{{colors.overlay_field.default.hex}}",
            "overlay_strong": "{{colors.overlay_strong.default.hex}}",
            "disabled_text": f"{{{{colors.on_surface.default.hex}}}}{dis_hex}",
            "knob_fill": st["knob_fill"],
            "border_alpha": border_alpha,
        }

    pal = tokens["color"][mode]
    surf = pal["surface"]
    on_surf = pal["on_surface"]
    outline_hex = blend_over_hex(pal["outline"], surf)
    return {
        "surface": surf,
        "surface_container": pal["surface_container"],
        "on_surface": on_surf,
        "on_surface_variant": pal["on_surface_variant"],
        "primary": pal["primary"],
        "on_primary": pal["on_primary"],
        "tertiary": pal["tertiary"],
        "error": pal["error"],
        "outline": outline_hex,
        "outline_variant": pal.get("outline_variant", outline_hex),
        "shadow": pal["shadow"],
        "overlay_idle": blend_over_hex(on_surf, surf, float(ov["idle"])),
        "overlay_subtle": blend_over_hex(on_surf, surf, float(ov["subtle"])),
        "overlay_hover": blend_over_hex(on_surf, surf, float(ov["hover"])),
        "overlay_field": blend_over_hex(on_surf, surf, float(ov["field"])),
        "overlay_strong": blend_over_hex(on_surf, surf, float(ov["strong"])),
        "disabled_text": f"{on_surf}{dis_hex}",
        "knob_fill": st["knob_fill"],
        "border_alpha": border_alpha,
    }


def _svg_el(parent: ET.Element, tag: str, **attrib: str) -> ET.Element:
    return ET.SubElement(parent, f"{{{SVG_NS}}}{tag}", attrib)


def _fmt(v: float) -> str:
    if abs(v - round(v)) < 1e-6:
        return str(int(round(v)))
    return f"{v:.4f}".rstrip("0").rstrip(".")


def _corner_fill_d(pos: str, x0: float, y0: float, c: float, r: float) -> str:
    x1, y1 = x0 + c, y0 + c
    if r <= 0:
        return f"M {_fmt(x0)},{_fmt(y0)} H {_fmt(x1)} V {_fmt(y1)} H {_fmt(x0)} Z"
    if pos == "topleft":
        return (
            f"M {_fmt(x1)},{_fmt(y0)} H {_fmt(x0 + r)} "
            f"A {_fmt(r)},{_fmt(r)} 0 0 0 {_fmt(x0)},{_fmt(y0 + r)} "
            f"V {_fmt(y1)} H {_fmt(x1)} Z"
        )
    if pos == "topright":
        return (
            f"M {_fmt(x0)},{_fmt(y0)} H {_fmt(x1 - r)} "
            f"A {_fmt(r)},{_fmt(r)} 0 0 1 {_fmt(x1)},{_fmt(y0 + r)} "
            f"V {_fmt(y1)} H {_fmt(x0)} Z"
        )
    if pos == "bottomright":
        return (
            f"M {_fmt(x0)},{_fmt(y0)} H {_fmt(x1)} V {_fmt(y1 - r)} "
            f"A {_fmt(r)},{_fmt(r)} 0 0 1 {_fmt(x1 - r)},{_fmt(y1)} "
            f"H {_fmt(x0)} Z"
        )
    if pos == "bottomleft":
        return (
            f"M {_fmt(x0)},{_fmt(y0)} H {_fmt(x1)} V {_fmt(y1)} H {_fmt(x0 + r)} "
            f"A {_fmt(r)},{_fmt(r)} 0 0 1 {_fmt(x0)},{_fmt(y1 - r)} Z"
        )
    raise ValueError(pos)


def _corner_border_d(pos: str, x0: float, y0: float, c: float, r: float, bw: float) -> str:
    x1, y1 = x0 + c, y0 + c
    ir = max(0.0, r - bw)
    in_off = max(r, bw)
    if pos == "topleft":
        inner = (
            f"A {_fmt(ir)},{_fmt(ir)} 0 0 1 {_fmt(x0 + r)},{_fmt(y0 + bw)}"
            if ir > 0
            else f"L {_fmt(x0 + bw)},{_fmt(y0 + bw)}"
        )
        return (
            f"M {_fmt(x0 + r)},{_fmt(y0)} A {_fmt(r)},{_fmt(r)} 0 0 0 {_fmt(x0)},{_fmt(y0 + r)} "
            f"V {_fmt(y1)} H {_fmt(x0 + bw)} V {_fmt(y0 + in_off)} {inner} H {_fmt(x1)} V {_fmt(y0)} Z"
        )
    if pos == "topright":
        inner = (
            f"A {_fmt(ir)},{_fmt(ir)} 0 0 0 {_fmt(x1 - r)},{_fmt(y0 + bw)}"
            if ir > 0
            else f"L {_fmt(x1 - bw)},{_fmt(y0 + bw)}"
        )
        return (
            f"M {_fmt(x0)},{_fmt(y0)} H {_fmt(x1 - r)} A {_fmt(r)},{_fmt(r)} 0 0 1 {_fmt(x1)},{_fmt(y0 + r)} "
            f"V {_fmt(y1)} H {_fmt(x1 - bw)} V {_fmt(y0 + in_off)} {inner} H {_fmt(x0)} Z"
        )
    if pos == "bottomright":
        inner = (
            f"A {_fmt(ir)},{_fmt(ir)} 0 0 0 {_fmt(x1 - bw)},{_fmt(y1 - r)}"
            if ir > 0
            else f"L {_fmt(x1 - bw)},{_fmt(y1 - bw)}"
        )
        return (
            f"M {_fmt(x1)},{_fmt(y0)} V {_fmt(y1 - r)} A {_fmt(r)},{_fmt(r)} 0 0 1 {_fmt(x1 - r)},{_fmt(y1)} "
            f"H {_fmt(x0)} V {_fmt(y1 - bw)} H {_fmt(x1 - in_off)} {inner} V {_fmt(y0)} Z"
        )
    if pos == "bottomleft":
        inner = (
            f"A {_fmt(ir)},{_fmt(ir)} 0 0 0 {_fmt(x0 + r)},{_fmt(y1 - bw)}"
            if ir > 0
            else f"L {_fmt(x0 + bw)},{_fmt(y1 - bw)}"
        )
        return (
            f"M {_fmt(x1)},{_fmt(y1)} H {_fmt(x0 + r)} A {_fmt(r)},{_fmt(r)} 0 0 1 {_fmt(x0)},{_fmt(y1 - r)} "
            f"V {_fmt(y0)} H {_fmt(x0 + bw)} V {_fmt(y1 - in_off)} {inner} H {_fmt(x1)} Z"
        )
    raise ValueError(pos)


def _emit_nine_slice(
    root: ET.Element,
    prefix: str,
    x: float,
    y: float,
    cw: float,
    ew: float,
    eh: float,
    r: float,
    *,
    fill: str | None,
    fill_opacity: str = "1",
    border_fill: str | None = None,
    border_opacity: str = "1",
    border_w: float = 1.0,
    bottom_accent: str | None = None,
    bottom_accent_h: float = 2.0,
    include_center: bool = True,
) -> None:
    """Emit transform-free 9-slice Kvantum element slices cleanly on canvas."""
    x_mid, x_r = x + cw, x + cw + ew
    y_mid, y_b = y + cw, y + cw + eh

    if include_center:
        g = _svg_el(root, "g", id=prefix)
        _svg_el(g, "rect", x=_fmt(x_mid), y=_fmt(y_mid), width=_fmt(ew), height=_fmt(eh), fill="#000000", opacity="0")
        if fill is not None:
            _svg_el(g, "rect", x=_fmt(x_mid), y=_fmt(y_mid), width=_fmt(ew), height=_fmt(eh), fill=fill, opacity=fill_opacity)

    # Edges: (suffix, rx, ry, rw, rh, border_rect)
    edges = [
        ("top", x_mid, y, ew, cw, (x_mid, y, ew, border_w)),
        ("bottom", x_mid, y_b, ew, cw, (x_mid, y_b + cw - border_w, ew, border_w)),
        ("left", x, y_mid, cw, eh, (x, y_mid, border_w, eh)),
        ("right", x_r, y_mid, cw, eh, (x_r + cw - border_w, y_mid, border_w, eh)),
    ]
    for suffix, ex, ey, er_w, er_h, br in edges:
        g = _svg_el(root, "g", id=f"{prefix}-{suffix}")
        _svg_el(g, "rect", x=_fmt(ex), y=_fmt(ey), width=_fmt(er_w), height=_fmt(er_h), fill="#000000", opacity="0")
        if fill is not None:
            _svg_el(g, "rect", x=_fmt(ex), y=_fmt(ey), width=_fmt(er_w), height=_fmt(er_h), fill=fill, opacity=fill_opacity)
        if border_fill is not None:
            bx, by, bw_r, bh_r = br
            _svg_el(g, "rect", x=_fmt(bx), y=_fmt(by), width=_fmt(bw_r), height=_fmt(bh_r), fill=border_fill, opacity=border_opacity)
        if bottom_accent is not None and suffix == "bottom":
            _svg_el(
                g,
                "rect",
                x=_fmt(ex),
                y=_fmt(ey + er_h - bottom_accent_h),
                width=_fmt(er_w),
                height=_fmt(bottom_accent_h),
                fill=bottom_accent,
                opacity="1",
            )

    corners = [
        ("topleft", x, y),
        ("topright", x_r, y),
        ("bottomleft", x, y_b),
        ("bottomright", x_r, y_b),
    ]
    for pos, cx0, cy0 in corners:
        g = _svg_el(root, "g", id=f"{prefix}-{pos}")
        _svg_el(g, "rect", x=_fmt(cx0), y=_fmt(cy0), width=_fmt(cw), height=_fmt(cw), fill="#000000", opacity="0")
        if fill is not None:
            _svg_el(g, "path", d=_corner_fill_d(pos, cx0, cy0, cw, r), fill=fill, opacity=fill_opacity)
        if border_fill is not None:
            _svg_el(g, "path", d=_corner_border_d(pos, cx0, cy0, cw, r, border_w), fill=border_fill, opacity=border_opacity)
        if bottom_accent is not None and pos in ("bottomleft", "bottomright"):
            # Clip-safe bottom indicator segment inside corner width
            if pos == "bottomleft":
                _svg_el(
                    g,
                    "rect",
                    x=_fmt(cx0 + max(0.0, r * 0.5)),
                    y=_fmt(cy0 + cw - bottom_accent_h),
                    width=_fmt(cw - max(0.0, r * 0.5)),
                    height=_fmt(bottom_accent_h),
                    fill=bottom_accent,
                    opacity="1",
                )
            else:
                _svg_el(
                    g,
                    "rect",
                    x=_fmt(cx0),
                    y=_fmt(cy0 + cw - bottom_accent_h),
                    width=_fmt(cw - max(0.0, r * 0.5)),
                    height=_fmt(bottom_accent_h),
                    fill=bottom_accent,
                    opacity="1",
                )


def _emit_scrollbar_slider(root: ET.Element, prefix: str, x: float, y: float, fill: str, opacity: str) -> None:
    """Emit 8px lane / 4px centered pill thumb (cw=4, r=2, 2px transparent gutter)."""
    cw, mid = 4.0, 8.0
    gutter = 2.0
    r = 2.0

    # Center (4..12, 4..12) -> solid pill interior; horizontal/vertical 9-slice joins at width/height=8
    g_c = _svg_el(root, "g", id=prefix)
    _svg_el(g_c, "rect", x=_fmt(x + cw), y=_fmt(y + cw), width=_fmt(mid), height=_fmt(mid), fill=fill, opacity=opacity)

    # Edges: each outer slice is 4px wide/tall with 2px transparent outer gutter + 2px inner thumb
    edges = [
        ("top", x + cw, y, mid, cw, x + cw, y + gutter, mid, cw - gutter),
        ("bottom", x + cw, y + cw + mid, mid, cw, x + cw, y + cw + mid, mid, cw - gutter),
        ("left", x, y + cw, cw, mid, x + gutter, y + cw, cw - gutter, mid),
        ("right", x + cw + mid, y + cw, cw, mid, x + cw + mid, y + cw, cw - gutter, mid),
    ]
    for suffix, ex, ey, ew_b, eh_b, ix, iy, iw, ih in edges:
        g = _svg_el(root, "g", id=f"{prefix}-{suffix}")
        _svg_el(g, "rect", x=_fmt(ex), y=_fmt(ey), width=_fmt(ew_b), height=_fmt(eh_b), fill="#000000", opacity="0")
        _svg_el(g, "rect", x=_fmt(ix), y=_fmt(iy), width=_fmt(iw), height=_fmt(ih), fill=fill, opacity=opacity)

    # Corners: 4x4 outer box, inner 2x2 quarter circle at r=2
    corners = [
        ("topleft", x, y, f"M {_fmt(x + 4)},{_fmt(y + 2)} A 2,2 0 0 0 {_fmt(x + 2)},{_fmt(y + 4)} H {_fmt(x + 4)} Z"),
        ("topright", x + cw + mid, y, f"M {_fmt(x + cw + mid)},{_fmt(y + 2)} A 2,2 0 0 1 {_fmt(x + cw + mid + 2)},{_fmt(y + 4)} H {_fmt(x + cw + mid)} Z"),
        ("bottomleft", x, y + cw + mid, f"M {_fmt(x + 2)},{_fmt(y + cw + mid)} A 2,2 0 0 0 {_fmt(x + 4)},{_fmt(y + cw + mid + 2)} V {_fmt(y + cw + mid)} Z"),
        ("bottomright", x + cw + mid, y + cw + mid, f"M {_fmt(x + cw + mid + 2)},{_fmt(y + cw + mid)} A 2,2 0 0 1 {_fmt(x + cw + mid)},{_fmt(y + cw + mid + 2)} V {_fmt(y + cw + mid)} Z"),
    ]
    for suffix, cx0, cy0, d in corners:
        g = _svg_el(root, "g", id=f"{prefix}-{suffix}")
        _svg_el(g, "rect", x=_fmt(cx0), y=_fmt(cy0), width=_fmt(cw), height=_fmt(cw), fill="#000000", opacity="0")
        _svg_el(g, "path", d=d, fill=fill, opacity=opacity)


def _emit_popup_shadow(
    root: ET.Element,
    defs: ET.Element,
    prefix: str,
    x: float,
    y: float,
    surface_container: str,
    on_surface: str,
    border_alpha: str,
    *,
    radius: float = 8.0,
    shadow_w: float = 6.0,
) -> None:
    """Emit r=8 popup shadow + single 1px border + hint rects using objectBoundingBox gradients."""
    grad_prefix = prefix.replace("-", "_")
    lin_specs = [
        ("top", "0", "1", "0", "0"),
        ("bottom", "0", "0", "0", "1"),
        ("left", "1", "0", "0", "0"),
        ("right", "0", "0", "1", "0"),
    ]
    for side, x1, y1, x2, y2 in lin_specs:
        lg = _svg_el(defs, "linearGradient", id=f"{grad_prefix}-lg-{side}", x1=x1, y1=y1, x2=x2, y2=y2)
        _svg_el(lg, "stop", offset="0", **{"stop-color": "#000000", "stop-opacity": "0.28"})
        _svg_el(lg, "stop", offset="0.5", **{"stop-color": "#000000", "stop-opacity": "0.10"})
        _svg_el(lg, "stop", offset="1", **{"stop-color": "#000000", "stop-opacity": "0"})

    rad_specs = [
        ("topleft", "1", "1"),
        ("topright", "0", "1"),
        ("bottomleft", "1", "0"),
        ("bottomright", "0", "0"),
    ]
    inner_stop = f"{radius / (radius + shadow_w):.4f}"
    for pos, cx_g, cy_g in rad_specs:
        rg = _svg_el(defs, "radialGradient", id=f"{grad_prefix}-rg-{pos}", cx=cx_g, cy=cy_g, fx=cx_g, fy=cy_g, r="1")
        _svg_el(rg, "stop", offset="0", **{"stop-color": "#000000", "stop-opacity": "0.28"})
        _svg_el(rg, "stop", offset=inner_stop, **{"stop-color": "#000000", "stop-opacity": "0.24"})
        _svg_el(rg, "stop", offset="0.78", **{"stop-color": "#000000", "stop-opacity": "0.09"})
        _svg_el(rg, "stop", offset="1", **{"stop-color": "#000000", "stop-opacity": "0"})

    cw = radius + shadow_w  # 14px outer corner slice (6px shadow + 8px rounded body)
    ew = 24.0
    eh = 24.0

    # Edges
    g_t = _svg_el(root, "g", id=f"{prefix}-shadow-top")
    _svg_el(g_t, "rect", x=_fmt(x + cw), y=_fmt(y), width=_fmt(ew), height=_fmt(shadow_w), fill=f"url(#{grad_prefix}-lg-top)")
    _svg_el(g_t, "rect", x=_fmt(x + cw), y=_fmt(y + shadow_w), width=_fmt(ew), height=_fmt(radius), fill=surface_container)
    _svg_el(g_t, "rect", x=_fmt(x + cw), y=_fmt(y + shadow_w), width=_fmt(ew), height="1", fill=on_surface, opacity=border_alpha)

    g_b = _svg_el(root, "g", id=f"{prefix}-shadow-bottom")
    _svg_el(g_b, "rect", x=_fmt(x + cw), y=_fmt(y + cw + eh + radius), width=_fmt(ew), height=_fmt(shadow_w), fill=f"url(#{grad_prefix}-lg-bottom)")
    _svg_el(g_b, "rect", x=_fmt(x + cw), y=_fmt(y + cw + eh), width=_fmt(ew), height=_fmt(radius), fill=surface_container)
    _svg_el(g_b, "rect", x=_fmt(x + cw), y=_fmt(y + cw + eh + radius - 1), width=_fmt(ew), height="1", fill=on_surface, opacity=border_alpha)

    g_l = _svg_el(root, "g", id=f"{prefix}-shadow-left")
    _svg_el(g_l, "rect", x=_fmt(x), y=_fmt(y + cw), width=_fmt(shadow_w), height=_fmt(eh), fill=f"url(#{grad_prefix}-lg-left)")
    _svg_el(g_l, "rect", x=_fmt(x + shadow_w), y=_fmt(y + cw), width=_fmt(radius), height=_fmt(eh), fill=surface_container)
    _svg_el(g_l, "rect", x=_fmt(x + shadow_w), y=_fmt(y + cw), width="1", height=_fmt(eh), fill=on_surface, opacity=border_alpha)

    g_r = _svg_el(root, "g", id=f"{prefix}-shadow-right")
    _svg_el(g_r, "rect", x=_fmt(x + cw + ew + radius), y=_fmt(y + cw), width=_fmt(shadow_w), height=_fmt(eh), fill=f"url(#{grad_prefix}-lg-right)")
    _svg_el(g_r, "rect", x=_fmt(x + cw + ew), y=_fmt(y + cw), width=_fmt(radius), height=_fmt(eh), fill=surface_container)
    _svg_el(g_r, "rect", x=_fmt(x + cw + ew + radius - 1), y=_fmt(y + cw), width="1", height=_fmt(eh), fill=on_surface, opacity=border_alpha)

    # Corners (each 14x14: outer 6px radial ring + inner 8px corner + 1px border arc)
    corner_coords = [
        ("topleft", x, y, x + shadow_w, y + shadow_w),
        ("topright", x + cw + ew, y, x + cw + ew, y + shadow_w),
        ("bottomleft", x, y + cw + eh, x + shadow_w, y + cw + eh),
        ("bottomright", x + cw + ew, y + cw + eh, x + cw + ew, y + cw + eh),
    ]
    for pos, ox, oy, ix, iy in corner_coords:
        g = _svg_el(root, "g", id=f"{prefix}-shadow-{pos}")
        _svg_el(g, "rect", x=_fmt(ox), y=_fmt(oy), width=_fmt(cw), height=_fmt(cw), fill="#000000", opacity="0")
        _svg_el(g, "path", d=_corner_border_d(pos, ox, oy, cw, cw, shadow_w), fill=f"url(#{grad_prefix}-rg-{pos})")
        _svg_el(g, "path", d=_corner_fill_d(pos, ix, iy, radius, radius), fill=surface_container)
        _svg_el(g, "path", d=_corner_border_d(pos, ix, iy, radius, radius, 1.0), fill=on_surface, opacity=border_alpha)

    # Hint rects (exact 6px thickness)
    _svg_el(root, "rect", id=f"{prefix}-shadow-hint-top", x=_fmt(x + cw + 11), y=_fmt(y), width="2", height=_fmt(shadow_w), fill=surface_container)
    _svg_el(root, "rect", id=f"{prefix}-shadow-hint-bottom", x=_fmt(x + cw + 11), y=_fmt(y + cw + eh + radius), width="2", height=_fmt(shadow_w), fill=surface_container)
    _svg_el(root, "rect", id=f"{prefix}-shadow-hint-left", x=_fmt(x), y=_fmt(y + cw + 11), width=_fmt(shadow_w), height="2", fill=surface_container)
    _svg_el(root, "rect", id=f"{prefix}-shadow-hint-right", x=_fmt(x + cw + ew + radius), y=_fmt(y + cw + 11), width=_fmt(shadow_w), height="2", fill=surface_container)


def _emit_checkbox(
    root: ET.Element,
    eid: str,
    x: float,
    y: float,
    *,
    checked: bool = False,
    tristate: bool = False,
    focused: bool = False,
    c: dict[str, str],
    ov: dict,
    on_accent_menu: bool = False,
) -> None:
    """Emit 16x16 r=4 checkbox matching NCheckbox & GTK check."""
    g = _svg_el(root, "g", id=eid)
    _svg_el(g, "rect", x=_fmt(x), y=_fmt(y), width="16", height="16", fill="#000000", opacity="0")

    if checked or tristate:
        bg_fill = c["on_primary"] if (on_accent_menu and focused) else c["primary"]
        fg_fill = c["primary"] if (on_accent_menu and focused) else c["on_primary"]
        bg_op = "1"
        _svg_el(g, "rect", x=_fmt(x), y=_fmt(y), width="16", height="16", rx="4", ry="4", fill=bg_fill, opacity=bg_op)
        if checked:
            # Crisp centered checkmark inside 16x16 (M 4.5,8.2 L 7.0,10.7 L 11.8,5.4 stroke-free filled poly)
            d = (
                f"M {_fmt(x + 11.8)},{_fmt(y + 4.8)} "
                f"L {_fmt(x + 12.8)},{_fmt(y + 5.8)} "
                f"L {_fmt(x + 7.0)},{_fmt(y + 11.6)} "
                f"L {_fmt(x + 3.4)},{_fmt(y + 8.0)} "
                f"L {_fmt(x + 4.4)},{_fmt(y + 7.0)} "
                f"L {_fmt(x + 7.0)},{_fmt(y + 9.6)} Z"
            )
            _svg_el(g, "path", d=d, fill=fg_fill)
        else:
            _svg_el(g, "rect", x=_fmt(x + 4), y=_fmt(y + 7), width="8", height="2", rx="1", ry="1", fill=fg_fill)
    else:
        if focused:
            _svg_el(
                g,
                "rect",
                x=_fmt(x),
                y=_fmt(y),
                width="16",
                height="16",
                rx="4",
                ry="4",
                fill=c["on_primary"] if on_accent_menu else c["on_surface"],
                opacity="0.12" if on_accent_menu else str(ov["idle"]),
            )
        border_col = c["on_primary"] if (on_accent_menu and focused) else (c["primary"] if focused else c["on_surface"])
        border_op = "0.90" if (on_accent_menu and focused) else ("1" if focused else str(ov["checked"]))
        # Closed 1px evenodd ring
        ring_d = (
            f"M {_fmt(x + 4)},{_fmt(y)} H {_fmt(x + 12)} A 4,4 0 0 1 {_fmt(x + 16)},{_fmt(y + 4)} "
            f"V {_fmt(y + 12)} A 4,4 0 0 1 {_fmt(x + 12)},{_fmt(y + 16)} H {_fmt(x + 4)} "
            f"A 4,4 0 0 1 {_fmt(x)},{_fmt(y + 12)} V {_fmt(y + 4)} A 4,4 0 0 1 {_fmt(x + 4)},{_fmt(y)} Z "
            f"M {_fmt(x + 4)},{_fmt(y + 1)} A 3,3 0 0 0 {_fmt(x + 1)},{_fmt(y + 4)} V {_fmt(y + 12)} "
            f"A 3,3 0 0 0 {_fmt(x + 4)},{_fmt(y + 15)} H {_fmt(x + 12)} A 3,3 0 0 0 {_fmt(x + 15)},{_fmt(y + 12)} "
            f"V {_fmt(y + 4)} A 3,3 0 0 0 {_fmt(x + 12)},{_fmt(y + 1)} Z"
        )
        _svg_el(g, "path", d=ring_d, fill=border_col, opacity=border_op, **{"fill-rule": "evenodd"})


def _emit_radio(
    root: ET.Element,
    eid: str,
    x: float,
    y: float,
    *,
    checked: bool = False,
    focused: bool = False,
    c: dict[str, str],
    ov: dict,
    on_accent_menu: bool = False,
) -> None:
    """Emit 16x16 circular radio button matching NRadioButton & GTK radio."""
    g = _svg_el(root, "g", id=eid)
    _svg_el(g, "rect", x=_fmt(x), y=_fmt(y), width="16", height="16", fill="#000000", opacity="0")
    cx, cy = x + 8.0, y + 8.0

    if checked:
        bg_fill = c["on_primary"] if (on_accent_menu and focused) else c["primary"]
        fg_fill = c["primary"] if (on_accent_menu and focused) else c["on_primary"]
        _svg_el(g, "circle", cx=_fmt(cx), cy=_fmt(cy), r="8", fill=bg_fill)
        _svg_el(g, "circle", cx=_fmt(cx), cy=_fmt(cy), r="3", fill=fg_fill)
    else:
        if focused:
            _svg_el(
                g,
                "circle",
                cx=_fmt(cx),
                cy=_fmt(cy),
                r="8",
                fill=c["on_primary"] if on_accent_menu else c["on_surface"],
                opacity="0.12" if on_accent_menu else str(ov["idle"]),
            )
        border_col = c["on_primary"] if (on_accent_menu and focused) else (c["primary"] if focused else c["on_surface"])
        border_op = "0.90" if (on_accent_menu and focused) else ("1" if focused else str(ov["checked"]))
        ring_d = (
            f"M {_fmt(cx)},{_fmt(cy - 8)} A 8,8 0 1 0 {_fmt(cx)},{_fmt(cy + 8)} A 8,8 0 1 0 {_fmt(cx)},{_fmt(cy - 8)} Z "
            f"M {_fmt(cx)},{_fmt(cy - 7)} A 7,7 0 1 1 {_fmt(cx)},{_fmt(cy + 7)} A 7,7 0 1 1 {_fmt(cx)},{_fmt(cy - 7)} Z"
        )
        _svg_el(g, "path", d=ring_d, fill=border_col, opacity=border_op, **{"fill-rule": "evenodd"})


def _emit_slider_knob(
    root: ET.Element,
    eid: str,
    x: float,
    y: float,
    *,
    state: str,
    c: dict[str, str],
    st: dict,
) -> None:
    """Emit 14x14 knob container holding 12px #ffffff knob + 1px hairline border."""
    g = _svg_el(root, "g", id=eid)
    _svg_el(g, "rect", x=_fmt(x), y=_fmt(y), width="14", height="14", fill="#000000", opacity="0")
    cx, cy = x + 7.0, y + 7.0
    if state == "disabled":
        border_col = c["on_surface"]
        border_op = str(st["disabled_alpha"])
        fill_op = str(st["disabled_alpha"])
    elif state in ("focused", "pressed"):
        border_col = c["primary"]
        border_op = "1"
        fill_op = "1"
    else:
        border_col = c["shadow"]
        border_op = str(st["knob_border_alpha"])
        fill_op = "1"
    # Outer 14px circle for border, inner 12px (r=6) #ffffff circle
    ring_d = (
        f"M {_fmt(cx)},{_fmt(cy - 7)} A 7,7 0 1 0 {_fmt(cx)},{_fmt(cy + 7)} A 7,7 0 1 0 {_fmt(cx)},{_fmt(cy - 7)} Z "
        f"M {_fmt(cx)},{_fmt(cy - 6)} A 6,6 0 1 1 {_fmt(cx)},{_fmt(cy + 6)} A 6,6 0 1 1 {_fmt(cx)},{_fmt(cy - 6)} Z"
    )
    _svg_el(g, "circle", cx=_fmt(cx), cy=_fmt(cy), r="6", fill=c["knob_fill"], opacity=fill_op)
    _svg_el(g, "path", d=ring_d, fill=border_col, opacity=border_op, **{"fill-rule": "evenodd"})


def _emit_pill_button(
    root: ET.Element,
    prefix: str,
    x: float,
    y: float,
    r: float,
    h: float,
    mid_w: float,
    *,
    fill: str,
    fill_opacity: str,
) -> None:
    """Emit 3-part semicircular pill frame (left cap + center + right cap)."""
    g_c = _svg_el(root, "g", id=prefix)
    _svg_el(g_c, "rect", x=_fmt(x + r), y=_fmt(y), width=_fmt(mid_w), height=_fmt(h), fill=fill, opacity=fill_opacity)

    g_l = _svg_el(root, "g", id=f"{prefix}-left")
    _svg_el(g_l, "rect", x=_fmt(x), y=_fmt(y), width=_fmt(r), height=_fmt(h), fill="#000000", opacity="0")
    _svg_el(
        g_l,
        "path",
        d=f"M {_fmt(x + r)},{_fmt(y)} A {_fmt(r)},{_fmt(r)} 0 0 0 {_fmt(x + r)},{_fmt(y + h)} Z",
        fill=fill,
        opacity=fill_opacity,
    )

    xr = x + r + mid_w
    g_r = _svg_el(root, "g", id=f"{prefix}-right")
    _svg_el(g_r, "rect", x=_fmt(xr), y=_fmt(y), width=_fmt(r), height=_fmt(h), fill="#000000", opacity="0")
    _svg_el(
        g_r,
        "path",
        d=f"M {_fmt(xr)},{_fmt(y)} A {_fmt(r)},{_fmt(r)} 0 0 1 {_fmt(xr)},{_fmt(y + h)} Z",
        fill=fill,
        opacity=fill_opacity,
    )


def build_kvantum_svg(tokens: dict, mode: str | None, dark_variant: bool) -> str:
    base_tree = ET.parse(KV_SRC_DIR / "base.svg")
    root = copy.deepcopy(base_tree.getroot())
    root.attrib["width"] = "960"
    root.attrib["height"] = "2800"

    # Strip old menu-shadow-* so we emit r=8 unified menu-shadow-* cleanly
    for parent in list(root.iter()):
        for child in list(parent):
            cid = child.attrib.get("id", "")
            if cid.startswith("menu-shadow-"):
                parent.remove(child)

    defs = root.find(f"{{{SVG_NS}}}defs")
    if defs is None:
        defs = ET.Element(f"{{{SVG_NS}}}defs")
        root.insert(0, defs)

    c = kv_color_ctx(tokens, mode, dark_variant=dark_variant)
    ov = tokens["overlay"]
    rad = tokens["radius"]
    brd = tokens["border"]
    ct = tokens["controls"]
    st = tokens["color"]["static"]

    btn_r = float(ct["button_radius"])
    btn_h = float(ct["button_height"])
    row_r = float(rad["radiusRow"])
    item_r = float(rad["radiusItem"])
    pop_r = float(rad["radiusPopup"])
    focus_w = float(brd["focus_width"])

    # Row 1 (y=1280): PanelButtonCommand (3-part pill, r=16, h=32 -> 44x32)
    y = 1280.0
    _emit_pill_button(root, "button-normal", 20, y, btn_r, btn_h, 12, fill=c["on_surface"], fill_opacity=str(ov["strong"]))
    _emit_pill_button(root, "button-focused", 80, y, btn_r, btn_h, 12, fill=c["on_surface"], fill_opacity=str(ov["checked"]))
    _emit_pill_button(root, "button-pressed", 140, y, btn_r, btn_h, 12, fill=c["primary"], fill_opacity="1")
    _emit_pill_button(root, "button-toggled", 200, y, btn_r, btn_h, 12, fill=c["primary"], fill_opacity="1")
    g_def = _svg_el(root, "g", id="button-default-indicator")
    _svg_el(g_def, "rect", x="260", y=_fmt(y), width="16", height="16", fill="#000000", opacity="0")

    # Row 2 (y=1350): ToolButton (tbutton-*, r=4, cw=4, ew=12, eh=12 -> 20x20)
    y = 1350.0
    _emit_nine_slice(root, "tbutton-normal", 20, y, row_r, 12, 12, row_r, fill=None)
    _emit_nine_slice(root, "tbutton-focused", 60, y, row_r, 12, 12, row_r, fill=c["on_surface"], fill_opacity=str(ov["hover"]))
    _emit_nine_slice(root, "tbutton-pressed", 100, y, row_r, 12, 12, row_r, fill=c["on_surface"], fill_opacity=str(ov["checked"]))
    _emit_nine_slice(root, "tbutton-toggled", 140, y, row_r, 12, 12, row_r, fill=c["on_surface"], fill_opacity=str(ov["checked"]))

    # Row 3 (y=1395): LineEdit & ComboBox (r=6, cw=6, ew=12, eh=12 -> 24x24)
    y = 1395.0
    _emit_nine_slice(root, "lineedit-normal", 20, y, item_r, 12, 12, item_r, fill=c["on_surface"], fill_opacity=str(ov["field"]))
    _emit_nine_slice(
        root, "lineedit-focused", 60, y, item_r, 12, 12, item_r,
        fill=c["on_surface"], fill_opacity=str(ov["field"]), border_fill=c["primary"], border_opacity="1", border_w=1.0,
    )
    _emit_nine_slice(root, "combo-normal", 110, y, item_r, 12, 12, item_r, fill=c["on_surface"], fill_opacity=str(ov["field"]))
    _emit_nine_slice(
        root, "combo-focused", 150, y, item_r, 12, 12, item_r,
        fill=c["on_surface"], fill_opacity=str(ov["field"]), border_fill=c["primary"], border_opacity="1", border_w=1.0,
    )

    # Row 4 (y=1445): CheckBox & RadioButton (16x16) + menu-checkbox & menu-radio
    y = 1445.0
    _emit_checkbox(root, "checkbox-normal", 20, y, c=c, ov=ov)
    _emit_checkbox(root, "checkbox-focused", 44, y, focused=True, c=c, ov=ov)
    _emit_checkbox(root, "checkbox-checked-normal", 68, y, checked=True, c=c, ov=ov)
    _emit_checkbox(root, "checkbox-checked-focused", 92, y, checked=True, focused=True, c=c, ov=ov)
    _emit_checkbox(root, "checkbox-tristate-normal", 116, y, tristate=True, c=c, ov=ov)
    _emit_checkbox(root, "checkbox-tristate-focused", 140, y, tristate=True, focused=True, c=c, ov=ov)

    _emit_radio(root, "radio-normal", 180, y, c=c, ov=ov)
    _emit_radio(root, "radio-focused", 204, y, focused=True, c=c, ov=ov)
    _emit_radio(root, "radio-checked-normal", 228, y, checked=True, c=c, ov=ov)
    _emit_radio(root, "radio-checked-focused", 252, y, checked=True, focused=True, c=c, ov=ov)

    y = 1475.0
    _emit_checkbox(root, "menu-checkbox-normal", 20, y, c=c, ov=ov, on_accent_menu=True)
    _emit_checkbox(root, "menu-checkbox-focused", 44, y, focused=True, c=c, ov=ov, on_accent_menu=True)
    _emit_checkbox(root, "menu-checkbox-checked-normal", 68, y, checked=True, c=c, ov=ov, on_accent_menu=True)
    _emit_checkbox(root, "menu-checkbox-checked-focused", 92, y, checked=True, focused=True, c=c, ov=ov, on_accent_menu=True)
    _emit_checkbox(root, "menu-checkbox-tristate-normal", 116, y, tristate=True, c=c, ov=ov, on_accent_menu=True)
    _emit_checkbox(root, "menu-checkbox-tristate-focused", 140, y, tristate=True, focused=True, c=c, ov=ov, on_accent_menu=True)

    _emit_radio(root, "menu-radio-normal", 180, y, c=c, ov=ov, on_accent_menu=True)
    _emit_radio(root, "menu-radio-focused", 204, y, focused=True, c=c, ov=ov, on_accent_menu=True)
    _emit_radio(root, "menu-radio-checked-normal", 228, y, checked=True, c=c, ov=ov, on_accent_menu=True)
    _emit_radio(root, "menu-radio-checked-focused", 252, y, checked=True, focused=True, c=c, ov=ov, on_accent_menu=True)

    # Row 5 (y=1515): Slider (cw=2, ew=8, eh=8, r=1 -> 12x12) + SliderCursor (14x14) + Tick
    y = 1515.0
    _emit_nine_slice(root, "slider-normal", 20, y, 2, 8, 8, 1, fill=c["on_surface"], fill_opacity=str(ov["strong"]), include_center=False)
    _emit_nine_slice(root, "slider-toggled", 50, y, 2, 8, 8, 1, fill=c["primary"], fill_opacity="1", include_center=False)
    _svg_el(root, "rect", id="slider-tick-normal", x="80", y=_fmt(y + 4), width="1", height="4", fill=c["on_surface_variant"])
    for idx, state in enumerate(("normal", "focused", "pressed", "disabled")):
        _emit_slider_knob(root, f"slidercursor-{state}", 100 + idx * 24, y, state=state, c=c, st=st)
        _emit_slider_knob(root, f"slidercursor-tickless-{state}", 200 + idx * 24, y, state=state, c=c, st=st)

    # Row 6 (y=1555): Progressbar & ProgressbarContents (2px, r=1)
    y = 1555.0
    _emit_nine_slice(root, "progress-normal", 20, y, 1, 8, 8, 1, fill=c["on_surface"], fill_opacity=str(ov["strong"]))
    _emit_nine_slice(root, "progress-pattern-normal", 50, y, 1, 8, 8, 1, fill=c["primary"], fill_opacity="1")
    _emit_nine_slice(root, "progress-pattern-disabled", 80, y, 1, 8, 8, 1, fill=c["on_surface"], fill_opacity=str(st["disabled_alpha"]))

    # Row 7 (y=1590): ScrollbarSlider (8px lane, 4px centered pill thumb, cw=4, r=2)
    y = 1590.0
    _emit_scrollbar_slider(root, "scrollbarslider-normal", 20, y, c["on_surface"], str(ov["indicator"]))
    _emit_scrollbar_slider(root, "scrollbarslider-focused", 50, y, c["on_surface"], str(ov["checked"]))
    _emit_scrollbar_slider(root, "scrollbarslider-pressed", 80, y, c["on_surface"], str(ov["press"]))

    # Row 8 (y=1630): MenuItem, MenuBarItem, ItemView, Tab, Focus
    y = 1630.0
    _emit_nine_slice(root, "menuitem-normal", 20, y, row_r, 12, 12, row_r, fill=c["primary"], fill_opacity="1")
    _emit_nine_slice(root, "menubaritem-focused", 60, y, row_r, 12, 12, row_r, fill=c["on_surface"], fill_opacity=str(ov["hover"]))
    _emit_nine_slice(root, "menubaritem-pressed", 100, y, row_r, 12, 12, row_r, fill=c["on_surface"], fill_opacity=str(ov["strong"]))
    _emit_nine_slice(root, "menubaritem-toggled", 140, y, row_r, 12, 12, row_r, fill=c["on_surface"], fill_opacity=str(ov["strong"]))

    _emit_nine_slice(root, "itemview-focused", 190, y, row_r, 12, 12, row_r, fill=c["on_surface"], fill_opacity=str(ov["hover"]))
    _emit_nine_slice(root, "itemview-pressed", 230, y, row_r, 12, 12, row_r, fill=c["primary"], fill_opacity="1")
    _emit_nine_slice(root, "itemview-toggled", 270, y, row_r, 12, 12, row_r, fill=c["primary"], fill_opacity="1")

    y = 1680.0
    _emit_nine_slice(root, "tab-normal", 20, y, item_r, 12, 12, item_r, fill=None)
    _emit_nine_slice(root, "tab-focused", 60, y, item_r, 12, 12, item_r, fill=c["on_surface"], fill_opacity=str(ov["hover"]))
    _emit_nine_slice(
        root, "tab-toggled", 100, y, item_r, 12, 12, item_r,
        fill=c["on_surface"], fill_opacity=str(ov["strong"]), bottom_accent=c["primary"], bottom_accent_h=2.0,
    )
    _emit_nine_slice(
        root, "focus", 150, y, row_r, 12, 12, row_r,
        fill=None, border_fill=c["primary"], border_opacity="0.85", border_w=focus_w, include_center=False,
    )

    # Row 9 (y=1735): Menu & ToolTip bodies + Shadows (r=8, cw=8, ew=24, eh=24 -> 40x40; shadows 52x52)
    y = 1735.0
    _emit_nine_slice(
        root, "menu-normal", 20, y, pop_r, 24, 24, pop_r,
        fill=c["surface_container"], fill_opacity="1", border_fill=c["on_surface"], border_opacity=c["border_alpha"], border_w=1.0,
    )
    _emit_popup_shadow(root, defs, "menu", 80, y, c["surface_container"], c["on_surface"], c["border_alpha"], radius=pop_r, shadow_w=6.0)

    _emit_nine_slice(
        root, "tooltip-normal", 160, y, pop_r, 24, 24, pop_r,
        fill=c["surface_container"], fill_opacity="1", border_fill=c["on_surface"], border_opacity=c["border_alpha"], border_w=1.0,
    )
    _emit_popup_shadow(root, defs, "tooltip", 220, y, c["surface_container"], c["on_surface"], c["border_alpha"], radius=pop_r, shadow_w=6.0)

    xml_body = ET.tostring(root, encoding="unicode")
    if mode is not None:
        pal = tokens["color"][mode]
        repls = {
            "{{colors.surface.default.hex}}": pal["surface"],
            "{{colors.surface_container.default.hex}}": pal["surface_container"],
            "{{colors.on_surface.default.hex}}": pal["on_surface"],
            "{{colors.on_surface_variant.default.hex}}": pal["on_surface_variant"],
            "{{colors.primary.default.hex}}": pal["primary"],
            "{{colors.on_primary.default.hex}}": pal["on_primary"],
            "{{colors.outline_variant.default.hex}}": pal.get("outline_variant", blend_over_hex(pal["outline"], pal["surface"])),
            "{{colors.error.default.hex}}": pal["error"],
        }
        for k, v in repls.items():
            xml_body = xml_body.replace(k, v)
    return '<?xml version="1.0" encoding="UTF-8"?>\n' + xml_body + "\n"


def render_kvconfig(tokens: dict, mode: str | None, dark_variant: bool) -> str:
    sc = tokens["spacing"]["semantic"]
    rad = tokens["radius"]
    ct = tokens["controls"]
    c = kv_color_ctx(tokens, mode, dark_variant=dark_variant)

    btn_r = int(ct["button_radius"])
    row_r = int(rad["radiusRow"])
    item_r = int(rad["radiusItem"])
    pop_r = int(rad["radiusPopup"])
    slider_groove = int(ct["slider_groove"])
    slider_knob = int(ct["slider_knob"])
    scroll_w = int(ct["scroll_width"])
    check_size = int(ct["check_size"])
    head_h = int(ct["head_height"])
    gap_atomic = int(sc["gap_atomic"])
    gap_row = int(sc["gap_row"])
    pad_panel = int(sc["pad_panel"])

    lines = [
        "[%General]",
        "author=nosd",
        "comment=Unified nosd Kvantum theme generated from spec/tokens.toml",
        "x11drag=menubar_and_primary_toolbar",
        "alt_mnemonic=true",
        "attach_active_tab=true",
        "composite=true",
        "menu_shadow_depth=6",
        "tooltip_shadow_depth=6",
        "spread_progressbar=true",
        f"progressbar_thickness={slider_groove}",
        "animate_states=true",
        "reduce_window_opacity=0",
        "reduce_menu_opacity=0",
        "respect_DE=true",
        "double_click=false",
        "translucent_windows=false",
        "blurring=false",
        "popup_blurring=false",
        "blur_translucent=false",
        "menu_blur_radius=0",
        "tooltip_blur_radius=0",
        "contrast=1.00",
        "intensity=1.00",
        "saturation=1.00",
        "shadowless_popup=false",
        "drag_from_buttons=false",
        "group_toolbar_buttons=false",
        f"toolbar_item_spacing={gap_atomic}",
        f"toolbar_interior_spacing={gap_atomic}",
        "toolbutton_style=1",
        "center_doc_tabs=false",
        "joined_inactive_tabs=false",
        "combo_as_lineedit=true",
        "combo_menu=true",
        "combo_focus_rect=false",
        "hide_combo_checkboxes=true",
        "inline_spin_indicators=true",
        "vertical_spin_indicators=false",
        f"spin_button_width={head_h}",
        "groupbox_top_label=true",
        "button_contents_shift=false",
        "fill_rubberband=true",
        "merge_menubar_with_toolbar=true",
        f"layout_spacing={gap_row}",
        f"layout_margin={pad_panel}",
        "small_icon_size=16",
        "large_icon_size=32",
        "button_icon_size=16",
        "toolbar_icon_size=16",
        f"slider_width={slider_groove}",
        f"slider_handle_width={slider_knob + 2}",
        f"slider_handle_length={slider_knob + 2}",
        f"scroll_width={scroll_w}",
        "scroll_min_extent=36",
        "scroll_arrows=false",
        "scrollbar_in_view=false",
        "transient_scrollbar=true",
        "transient_groove=true",
        f"check_size={check_size}",
        "textless_progressbar=false",
        "submenu_overlap=0",
        "submenu_delay=150",
        "tooltip_delay=0",
        "tree_branch_line=true",
        "scrollable_menu=false",
        "no_inactiveness=false",
        "no_window_pattern=true",
        "opaque=",
        "dialog_button_layout=0",
        "click_behavior=0",
        "",
        "[GeneralColors]",
        f"window.color={c['surface']}",
        f"base.color={c['surface']}",
        f"alt.base.color={c['surface']}",
        f"button.color={c['overlay_strong']}",
        f"light.color={c['overlay_hover']}",
        f"mid.light.color={c['overlay_subtle']}",
        f"dark.color={c['outline']}",
        f"mid.color={c['outline_variant']}",
        f"highlight.color={c['primary']}",
        f"inactive.highlight.color={c['primary']}",
        f"text.color={c['on_surface']}",
        f"window.text.color={c['on_surface']}",
        f"button.text.color={c['on_surface']}",
        f"disabled.text.color={c['disabled_text']}",
        f"tooltip.text.color={c['on_surface']}",
        f"highlight.text.color={c['on_primary']}",
        f"link.color={c['primary']}",
        f"link.visited.color={c['tertiary']}",
        f"progress.indicator.text.color={c['on_surface']}",
        f"inactive.window.color={c['surface']}",
        f"inactive.window.text.color={c['on_surface_variant']}",
        f"inactive.base.color={c['surface']}",
        f"inactive.alt.base.color={c['surface']}",
        f"inactive.text.color={c['on_surface_variant']}",
        f"inactive.highlight.text.color={c['on_primary']}",
        f"progress.inactive.indicator.text.color={c['on_surface_variant']}",
        f"shadow.color={c['shadow']}",
        f"tooltip.base.color={c['surface_container']}",
        "",
        "[Hacks]",
        "transparent_ktitle_label=true",
        "transparent_dolphin_view=true",
        "transparent_pcmanfm_sidepane=true",
        "transparent_pcmanfm_view=true",
        "transparent_menutitle=true",
        "transparent_arrow_button=true",
        "blur_translucent=false",
        "blur_only_active_window=true",
        "respect_darkness=true",
        "kcapacitybar_as_progressbar=true",
        "force_size_grip=true",
        "iconless_pushbutton=false",
        "iconless_menu=false",
        "disabled_icon_opacity=38",
        "lxqtmainmenu_iconsize=16",
        "normal_default_pushbutton=true",
        "single_top_toolbar=true",
        "tint_on_mouseover=0",
        "no_selection_tint=true",
        "middle_click_scroll=false",
        "opaque_colors=false",
        "kinetic_scrolling=false",
        "scroll_jump_workaround=true",
        "centered_forms=false",
        "noninteger_translucency=false",
        "style_vertical_toolbars=false",
        "",
        "[PanelButtonCommand]",
        "frame=true",
        "frame.element=button",
        "frame.top=0",
        "frame.bottom=0",
        f"frame.left={btn_r}",
        f"frame.right={btn_r}",
        "frame.expansion=0",
        "interior=true",
        "interior.element=button",
        "indicator.element=arrow",
        "indicator.size=8",
        f"text.normal.color={c['on_surface']}",
        f"text.focus.color={c['on_surface']}",
        f"text.press.color={c['on_primary']}",
        f"text.toggle.color={c['on_primary']}",
        f"text.disabled.color={c['disabled_text']}",
        f"highlight.text.color={c['on_primary']}",
        "text.shadow=0",
        "text.margin.top=9",
        "text.margin.bottom=9",
        "text.margin.left=0",
        "text.margin.right=0",
        "text.iconspacing=4",
        "",
        "[PanelButtonTool]",
        "inherits=PanelButtonCommand",
        "frame=true",
        "frame.element=tbutton",
        "interior=true",
        "interior.element=tbutton",
        f"frame.top={row_r}",
        f"frame.bottom={row_r}",
        f"frame.left={row_r}",
        f"frame.right={row_r}",
        "frame.expansion=0",
        f"text.normal.color={c['on_surface']}",
        f"text.focus.color={c['on_surface']}",
        f"text.press.color={c['on_surface']}",
        f"text.toggle.color={c['on_surface']}",
        f"text.disabled.color={c['disabled_text']}",
        "text.bold=false",
        "text.margin.top=4",
        "text.margin.bottom=4",
        "text.margin.left=8",
        "text.margin.right=8",
        "indicator.element=arrow",
        "indicator.size=8",
        "",
        "[ToolbarButton]",
        "inherits=PanelButtonTool",
        "frame=true",
        "frame.element=tbutton",
        "interior=true",
        "interior.element=tbutton",
        f"frame.top={row_r}",
        f"frame.bottom={row_r}",
        f"frame.left={row_r}",
        f"frame.right={row_r}",
        "frame.expansion=0",
        "indicator.element=tarrow",
        f"text.normal.color={c['on_surface']}",
        f"text.focus.color={c['on_surface']}",
        f"text.press.color={c['on_surface']}",
        f"text.toggle.color={c['on_surface']}",
        f"text.disabled.color={c['disabled_text']}",
        "text.bold=false",
        "text.margin.top=4",
        "text.margin.bottom=4",
        "text.margin.left=8",
        "text.margin.right=8",
        "",
        "[Dock]",
        "inherits=PanelButtonCommand",
        "interior.element=dock",
        "frame.element=dock",
        "frame.top=1",
        "frame.bottom=1",
        "frame.left=1",
        "frame.right=1",
        f"text.normal.color={c['on_surface']}",
        f"text.focus.color={c['on_surface']}",
        f"text.press.color={c['on_surface']}",
        f"text.toggle.color={c['on_surface']}",
        "",
        "[DockTitle]",
        "inherits=PanelButtonCommand",
        "frame=false",
        "interior=false",
        f"text.normal.color={c['on_surface']}",
        f"text.focus.color={c['on_surface']}",
        f"text.press.color={c['on_surface']}",
        f"text.toggle.color={c['on_surface']}",
        "text.bold=false",
        "",
        "[IndicatorSpinBox]",
        "inherits=PanelButtonCommand",
        "frame=true",
        "interior=true",
        "frame.top=2",
        "frame.bottom=2",
        "frame.left=2",
        "frame.right=2",
        "indicator.element=spin",
        "indicator.size=8",
        f"text.normal.color={c['on_surface']}",
        f"text.focus.color={c['on_surface']}",
        f"text.press.color={c['on_surface']}",
        f"text.toggle.color={c['on_surface']}",
        "text.margin.top=2",
        "text.margin.bottom=2",
        "text.margin.left=2",
        "text.margin.right=2",
        "",
        "[RadioButton]",
        "inherits=PanelButtonCommand",
        "frame=false",
        "interior.element=radio",
        f"text.normal.color={c['on_surface']}",
        f"text.focus.color={c['on_surface']}",
        f"text.press.color={c['on_surface']}",
        f"text.toggle.color={c['on_surface']}",
        "min_width=+0.3font",
        "min_height=+0.3font",
        "",
        "[CheckBox]",
        "inherits=PanelButtonCommand",
        "frame=false",
        "interior.element=checkbox",
        f"text.normal.color={c['on_surface']}",
        f"text.focus.color={c['on_surface']}",
        f"text.press.color={c['on_surface']}",
        f"text.toggle.color={c['on_surface']}",
        "min_width=+0.3font",
        "min_height=+0.3font",
        "",
        "[Focus]",
        "inherits=PanelButtonCommand",
        "frame=false",
        "interior=false",
        "frame.element=focus",
        f"frame.top={row_r}",
        f"frame.bottom={row_r}",
        f"frame.left={row_r}",
        f"frame.right={row_r}",
        "frame.patternsize=14",
        "",
        "[GenericFrame]",
        "inherits=PanelButtonCommand",
        "frame=true",
        "interior=false",
        "frame.element=common",
        "interior.element=common",
        "frame.top=1",
        "frame.bottom=1",
        "frame.left=1",
        "frame.right=1",
        "text.margin=0",
        "",
        "[LineEdit]",
        "inherits=PanelButtonCommand",
        "frame.element=lineedit",
        "interior.element=lineedit",
        f"frame.top={item_r}",
        f"frame.bottom={item_r}",
        f"frame.left={item_r}",
        f"frame.right={item_r}",
        f"text.normal.color={c['on_surface']}",
        f"text.focus.color={c['on_surface']}",
        f"text.press.color={c['on_surface']}",
        f"text.toggle.color={c['on_surface']}",
        f"text.disabled.color={c['disabled_text']}",
        "text.margin.top=4",
        "text.margin.bottom=4",
        "text.margin.left=8",
        "text.margin.right=8",
        "",
        "[ToolbarLineEdit]",
        "inherits=LineEdit",
        "frame.element=lineedit",
        "interior.element=lineedit",
        "",
        "[DropDownButton]",
        "inherits=PanelButtonCommand",
        "indicator.element=arrow-down",
        "",
        "[IndicatorArrow]",
        "indicator.element=arrow",
        "indicator.size=8",
        "",
        "[ToolboxTab]",
        "inherits=PanelButtonCommand",
        f"text.normal.color={c['on_surface']}",
        f"text.press.color={c['on_surface']}",
        f"text.focus.color={c['on_surface']}",
        f"text.toggle.color={c['on_surface']}",
        "",
        "[Tab]",
        "inherits=PanelButtonCommand",
        "interior.element=tab",
        "frame.element=tab",
        "indicator.element=tab",
        "indicator.size=22",
        f"frame.top={item_r}",
        f"frame.bottom={item_r}",
        f"frame.left={item_r}",
        f"frame.right={item_r}",
        "text.margin.left=8",
        "text.margin.right=8",
        "text.margin.top=4",
        "text.margin.bottom=4",
        f"text.normal.color={c['on_surface']}",
        f"text.focus.color={c['on_surface']}",
        f"text.press.color={c['on_surface']}",
        f"text.toggle.color={c['on_surface']}",
        "frame.expansion=0",
        "text.bold=false",
        "",
        "[TabFrame]",
        "inherits=PanelButtonCommand",
        "frame.element=tabframe",
        "interior.element=tabframe",
        f"frame.top={item_r}",
        f"frame.bottom={item_r}",
        f"frame.left={item_r}",
        f"frame.right={item_r}",
        "",
        "[TreeExpander]",
        "inherits=PanelButtonCommand",
        "indicator.size=8",
        "indicator.element=tree",
        "",
        "[HeaderSection]",
        "inherits=PanelButtonCommand",
        "interior.element=header",
        "frame.element=header",
        "frame.top=0",
        "frame.bottom=1",
        "frame.left=1",
        "frame.right=1",
        f"text.normal.color={c['on_surface']}",
        f"text.focus.color={c['on_surface']}",
        f"text.press.color={c['on_surface']}",
        f"text.toggle.color={c['on_surface']}",
        "frame.expansion=0",
        "",
        "[SizeGrip]",
        "indicator.element=resize-grip",
        "",
        "[Toolbar]",
        "inherits=PanelButtonCommand",
        "indicator.element=toolbar",
        "indicator.size=5",
        "text.margin=0",
        "interior.element=menubar",
        "frame.element=menubar",
        f"text.normal.color={c['on_surface']}",
        f"text.focus.color={c['on_surface']}",
        f"text.press.color={c['on_surface']}",
        f"text.toggle.color={c['on_surface']}",
        f"frame.left={item_r}",
        f"frame.right={item_r}",
        "frame.top=0",
        "frame.bottom=1",
        "frame.expansion=0",
        "",
        "[Slider]",
        "inherits=PanelButtonCommand",
        "frame.element=slider",
        "interior.element=slider",
        "focusFrame=true",
        "frame.top=2",
        "frame.bottom=2",
        "frame.left=2",
        "frame.right=2",
        "",
        "[SliderCursor]",
        "inherits=PanelButtonCommand",
        "frame=false",
        "interior.element=slidercursor",
        "",
        "[Progressbar]",
        "inherits=PanelButtonCommand",
        "frame.element=progress",
        "interior.element=progress",
        "frame.top=1",
        "frame.bottom=1",
        "frame.left=1",
        "frame.right=1",
        "frame.expansion=0",
        "text.margin=0",
        f"text.normal.color={c['on_surface']}",
        f"text.focus.color={c['on_surface']}",
        f"text.press.color={c['on_surface']}",
        f"text.toggle.color={c['on_surface']}",
        "text.bold=false",
        "",
        "[ProgressbarContents]",
        "inherits=PanelButtonCommand",
        "frame=true",
        "frame.element=progress-pattern",
        "interior.element=progress-pattern",
        "frame.top=1",
        "frame.bottom=1",
        "frame.left=1",
        "frame.right=1",
        "frame.expansion=0",
        "",
        "[ItemView]",
        "inherits=PanelButtonCommand",
        "text.margin=0",
        "frame.element=itemview",
        "interior.element=itemview",
        f"frame.top={row_r}",
        f"frame.bottom={row_r}",
        f"frame.left={row_r}",
        f"frame.right={row_r}",
        "text.margin.top=0",
        "text.margin.bottom=0",
        "text.margin.left=8",
        "text.margin.right=8",
        f"text.normal.color={c['on_surface']}",
        f"text.focus.color={c['on_surface']}",
        f"text.press.color={c['on_primary']}",
        f"text.toggle.color={c['on_primary']}",
        "min_width=+0.3font",
        "min_height=+0.3font",
        "frame.expansion=0",
        "",
        "[Splitter]",
        "interior.element=splitter",
        "frame=false",
        "indicator.size=0",
        "",
        "[Scrollbar]",
        "inherits=PanelButtonCommand",
        "indicator.element=arrow",
        "indicator.size=12",
        "",
        "[ScrollbarSlider]",
        "inherits=PanelButtonCommand",
        "frame.element=scrollbarslider",
        "interior=true",
        "interior.element=scrollbarslider",
        "frame.left=4",
        "frame.right=4",
        "frame.top=4",
        "frame.bottom=4",
        "indicator.element=grip",
        "indicator.size=12",
        "",
        "[ScrollbarGroove]",
        "inherits=PanelButtonCommand",
        "interior=false",
        "frame=false",
        "",
        "[Menu]",
        "inherits=PanelButtonCommand",
        f"frame.top={pop_r}",
        f"frame.bottom={pop_r}",
        f"frame.left={pop_r}",
        f"frame.right={pop_r}",
        "frame.element=menu",
        "interior.element=menu",
        f"text.normal.color={c['on_surface']}",
        "text.shadow=false",
        "frame.expansion=0",
        "text.bold=false",
        "",
        "[MenuItem]",
        "inherits=PanelButtonCommand",
        "frame=true",
        "frame.element=menuitem",
        "interior.element=menuitem",
        "indicator.element=menuitem",
        f"text.normal.color={c['on_surface']}",
        f"text.focus.color={c['on_primary']}",
        f"text.press.color={c['on_primary']}",
        f"text.toggle.color={c['on_primary']}",
        f"text.disabled.color={c['disabled_text']}",
        "text.margin.top=4",
        "text.margin.bottom=4",
        "text.margin.left=8",
        "text.margin.right=8",
        f"frame.top={row_r}",
        f"frame.bottom={row_r}",
        f"frame.left={row_r}",
        f"frame.right={row_r}",
        "text.bold=false",
        "frame.expansion=0",
        "",
        "[MenuBar]",
        "inherits=PanelButtonCommand",
        "frame.element=menubar",
        "interior.element=menubar",
        "frame.bottom=0",
        f"text.normal.color={c['on_surface']}",
        f"text.focus.color={c['on_surface']}",
        f"text.press.color={c['on_surface']}",
        f"text.toggle.color={c['on_surface']}",
        "frame.expansion=0",
        "text.bold=false",
        "",
        "[MenuBarItem]",
        "inherits=PanelButtonCommand",
        "interior=true",
        "interior.element=menubaritem",
        "frame.element=menubaritem",
        f"frame.top={row_r}",
        f"frame.bottom={row_r}",
        f"frame.left={row_r}",
        f"frame.right={row_r}",
        "text.margin.left=8",
        "text.margin.right=8",
        "text.margin.top=2",
        "text.margin.bottom=2",
        f"text.normal.color={c['on_surface']}",
        f"text.focus.color={c['on_surface']}",
        f"text.press.color={c['on_surface']}",
        f"text.toggle.color={c['on_surface']}",
        "text.bold=false",
        "min_width=+0.3font",
        "min_height=+0.3font",
        "frame.expansion=0",
        "",
        "[TitleBar]",
        "inherits=PanelButtonCommand",
        "frame=false",
        "text.margin.top=2",
        "text.margin.bottom=2",
        "text.margin.left=2",
        "text.margin.right=2",
        "interior.element=titlebar",
        "indicator.size=16",
        "indicator.element=mdi",
        f"text.normal.color={c['on_surface']}",
        f"text.focus.color={c['on_surface']}",
        f"text.press.color={c['on_surface']}",
        f"text.toggle.color={c['on_surface']}",
        "text.bold=false",
        "text.italic=true",
        "frame.expansion=0",
        "",
        "[ComboBox]",
        "inherits=PanelButtonCommand",
        "frame.element=combo",
        "interior.element=combo",
        f"frame.top={item_r}",
        f"frame.bottom={item_r}",
        f"frame.left={item_r}",
        f"frame.right={item_r}",
        "text.margin.top=4",
        "text.margin.bottom=4",
        "text.margin.left=8",
        "text.margin.right=8",
        f"text.normal.color={c['on_surface']}",
        f"text.focus.color={c['on_surface']}",
        f"text.press.color={c['on_surface']}",
        f"text.toggle.color={c['on_surface']}",
        f"text.disabled.color={c['disabled_text']}",
        "",
        "[GroupBox]",
        "inherits=GenericFrame",
        "frame=false",
        "text.shadow=0",
        "text.margin=0",
        f"text.normal.color={c['on_surface']}",
        f"text.focus.color={c['on_surface']}",
        "text.bold=false",
        "frame.expansion=0",
        "",
        "[TabBarFrame]",
        "inherits=GenericFrame",
        "frame=false",
        "interior=false",
        "",
        "[ToolTip]",
        "inherits=GenericFrame",
        f"frame.top={pop_r}",
        f"frame.bottom={pop_r}",
        f"frame.left={pop_r}",
        f"frame.right={pop_r}",
        "interior=true",
        "text.shadow=0",
        "text.margin=8",
        "interior.element=tooltip",
        "frame.element=tooltip",
        f"text.normal.color={c['on_surface']}",
        f"text.focus.color={c['on_surface']}",
        f"text.press.color={c['on_surface']}",
        f"text.toggle.color={c['on_surface']}",
        "frame.expansion=6",
        "",
        "[StatusBar]",
        "inherits=GenericFrame",
        "frame=false",
        "interior=false",
        "",
        "[Window]",
        "interior=true",
        "interior.element=window",
        "frame=true",
        "frame.element=window",
        "frame.bottom=10",
        "frame.top=10",
    ]
    return "\n".join(lines) + "\n"


def desired_outputs(tokens: dict) -> dict[Path, str]:
    outputs: dict[Path, str] = {}
    dark_3 = render_static_gtk(tokens, "dark", 3)
    light_3 = render_static_gtk(tokens, "light", 3)
    dark_4 = render_static_gtk(tokens, "dark", 4)
    light_4 = render_static_gtk(tokens, "light", 4)

    outputs[GTK_PKG_DIR / "nosd" / "gtk-3.0" / "gtk.css"] = light_3
    outputs[GTK_PKG_DIR / "nosd" / "gtk-3.0" / "gtk-dark.css"] = dark_3
    outputs[GTK_PKG_DIR / "nosd-dark" / "gtk-3.0" / "gtk.css"] = dark_3
    outputs[GTK_PKG_DIR / "nosd-dark" / "gtk-3.0" / "gtk-dark.css"] = dark_3

    outputs[GTK_PKG_DIR / "nosd" / "gtk-4.0" / "gtk.css"] = light_4
    outputs[GTK_PKG_DIR / "nosd" / "gtk-4.0" / "gtk-dark.css"] = dark_4
    outputs[GTK_PKG_DIR / "nosd-dark" / "gtk-4.0" / "gtk.css"] = dark_4
    outputs[GTK_PKG_DIR / "nosd-dark" / "gtk-4.0" / "gtk-dark.css"] = dark_4

    outputs[TEMPLATES_DIR / "gtk3.css"] = render_template_gtk(tokens, 3)
    outputs[TEMPLATES_DIR / "gtk4.css"] = render_template_gtk(tokens, 4)

    outputs[TEMPLATES_DIR / "kvantum-nosd.svg"] = build_kvantum_svg(tokens, mode=None, dark_variant=False)
    outputs[TEMPLATES_DIR / "kvantum-nosd.kvconfig"] = render_kvconfig(tokens, mode=None, dark_variant=False)
    outputs[TEMPLATES_DIR / "kvantum-nosd-dark.svg"] = build_kvantum_svg(tokens, mode=None, dark_variant=True)
    outputs[TEMPLATES_DIR / "kvantum-nosd-dark.kvconfig"] = render_kvconfig(tokens, mode=None, dark_variant=True)

    outputs[KV_PKG_DIR / "nosd" / "nosd.svg"] = build_kvantum_svg(tokens, mode="light", dark_variant=False)
    outputs[KV_PKG_DIR / "nosd" / "nosd.kvconfig"] = render_kvconfig(tokens, mode="light", dark_variant=False)
    outputs[KV_PKG_DIR / "nosd" / "nosdDark.svg"] = build_kvantum_svg(tokens, mode="dark", dark_variant=True)
    outputs[KV_PKG_DIR / "nosd" / "nosdDark.kvconfig"] = render_kvconfig(tokens, mode="dark", dark_variant=True)
    return outputs


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--check", action="store_true", help="verify outputs match spec/tokens.toml")
    args = ap.parse_args()

    tokens = load_tokens()
    outputs = desired_outputs(tokens)

    if args.check:
        drifts: list[Path] = []
        for path, content in sorted(outputs.items()):
            current = path.read_text(encoding="utf-8") if path.exists() else None
            if current != content:
                drifts.append(path.relative_to(ROOT))
        if drifts:
            print("gen-themes --check: drift detected in:")
            for rel in drifts:
                print(f"  - {rel}")
            return 1
        print(f"gen-themes ok: {len(outputs)} generated files match spec/tokens.toml")
        return 0

    for path, content in sorted(outputs.items()):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content, encoding="utf-8")
        print(f"wrote {path.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())

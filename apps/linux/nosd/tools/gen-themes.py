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

Usage:
  python3 tools/gen-themes.py           # write generated files
  python3 tools/gen-themes.py --check   # exit non-zero on any drift
"""

from __future__ import annotations

import argparse
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TOKENS_PATH = ROOT / "spec" / "tokens.toml"
GTK_SRC_DIR = ROOT / "tools" / "theme-src" / "gtk"
GTK_PKG_DIR = ROOT / "packages" / "nosd-gtk-theme"
TEMPLATES_DIR = ROOT / "packages" / "nosdshell" / "Assets" / "Templates"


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

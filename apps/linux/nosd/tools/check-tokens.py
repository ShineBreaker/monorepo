#!/usr/bin/env python3
"""spec/tokens.toml 全量一致性检查（nosd monorepo）

检查项：
1. GTK CSS 的圆角字面值与派生 -gtk-outline-radius 均落在 tokens.toml [radius] 体系内，
   button / button.pill / .linked button 与 switch 遵循各自控制几何豁免规则。
2. GTK3/GTK4 卫生与契约：nosd-dark/index.theme、暗色 CSS 逐字节同源、
   非 @define-color 行零硬编码颜色（hex 与 rgb/rgba）、GTK4 禁用已废弃的 GTK3 属性。
3. cinnamon/ 与 gnome-shell/ 下不得出现 @xxx 颜色引用或 @define-color。
4. [spacing]、[radius]、[overlay]、[controls]、[color] 全量对齐 Style.qml、Colors.qml、
   Deepin.json、GTK 模板（gtk3.css/gtk4.css）与 GTK 静态样式表。
5. Kvantum 全 4 套配对（nosd/nosdDark 静态包与 kvantum-nosd{,-dark} shell 模板）：
   [GeneralColors] 28 角色完备、[%General] 几何令牌一致、SVG XML 良构且无断裂 #id 引用，
   并禁止旧 KvLibadwaita / kvantum-colloid 残留文件存在。
6. 调用 tools/gen-themes.py --check 校验派生产物零漂移。

用法: tools/check-tokens.py [--stats] [nosd 仓根目录]
退出码: 0 = 全部通过；1 = 存在漂移（打印每一项）。
"""
import json
import re
import subprocess
import sys
import tomllib
import xml.etree.ElementTree as ET
from pathlib import Path

GTK_PKG = Path("packages") / "nosd-gtk-theme"
KVANTUM_PKG = Path("packages") / "nosd-kvantum-theme"
SHELL_PKG = Path("packages") / "nosdshell"
THEME_DIRS = ("nosd", "nosd-dark")
GTK_SUBDIRS = ("gtk-3.0", "gtk-4.0")

# Kvantum 的 QPalette 角色全集。standardPalette() 只填充在 [GeneralColors]
# 里出现过的角色，其余保持 QPalette 默认构造值，所以必须全部给出。
GENERAL_COLOR_ROLES = {
    "window",
    "window.text",
    "base",
    "alt.base",
    "button",
    "button.text",
    "text",
    "light",
    "mid.light",
    "dark",
    "mid",
    "highlight",
    "highlight.text",
    "disabled.text",
    "shadow",
    "link",
    "link.visited",
    "tooltip.base",
    "tooltip.text",
    "progress.indicator.text",
    "progress.inactive.indicator.text",
    "inactive.window",
    "inactive.window.text",
    "inactive.base",
    "inactive.alt.base",
    "inactive.text",
    "inactive.highlight",
    "inactive.highlight.text",
}
LONG_PROPS = (
    "border-top-left-radius",
    "border-top-right-radius",
    "border-bottom-left-radius",
    "border-bottom-right-radius",
)
OUTLINE_PROP = "-gtk-outline-radius"
# St（Cinnamon / GNOME Shell）不认 @define-color 与任何 @xxx 颜色引用，
# 只有 at-rule 本身合法；这两类目录下的 @ 引用会让整条规则退化。
ST_SUBDIRS = ("cinnamon", "gnome-shell")
AT_RULE_ALLOW = {
    "import", "charset", "keyframes", "-webkit-keyframes", "font-face",
    "media", "supports", "namespace", "page",
}


def strip_comments(text: str) -> str:
    """把 /* ... */ 换成空格，保留换行，使偏移与行号仍可对上原文件。"""
    def mask(comment):
        return "\n".join(" " * len(line) for line in comment[0].split("\n"))

    return re.sub(r"/\*.*?(?:\*/|\Z)", mask, text, flags=re.S)


def _vertical_extras(text: str, block_id: int) -> float:
    """同一规则内上下 padding + 上下边框之和（GTK3 内容高语义补差）。"""
    if block_id < 0:
        return 0.0
    depth = 0
    end = block_id
    for i in range(block_id, len(text)):
        if text[i] == "{":
            depth += 1
        elif text[i] == "}":
            depth -= 1
            if depth == 0:
                end = i
                break
    block = text[block_id:end]
    extra = 0.0
    m = re.search(r"(?:^|;)\s*padding\s*:\s*([^;]+)", block)
    if m:
        nums = [float(p.rstrip("px")) for p in m.group(1).split()]
        if nums:
            extra += 2 * nums[0]
    m = re.search(r"(?:^|;)\s*border\s*:\s*([^;]+)", block)
    if m and m.group(1).strip() != "none":
        bm = re.match(r"\s*([0-9.]+)px", m.group(1))
        if bm:
            extra += 2 * float(bm.group(1))
    return extra


def iter_decls(text: str):
    """逐个产出 (selector, prop, value, block_id, offset)。

    block_id 用开块 '{' 的偏移标识，用来把同一规则内的声明归到一组
    （派生圆角要看同规则的 outline-offset）。
    """
    stack = []
    start = 0
    for delim in re.finditer(r"[{};]", text):
        end = delim.start()
        fragment = text[start:end]
        if delim[0] == "{":
            stack.append((fragment.strip(), end))
        else:
            prop, colon, val = fragment.partition(":")
            if colon:
                selector, block = stack[-1] if stack else ("", -1)
                off = start + len(fragment) - len(fragment.lstrip())
                yield selector, prop.strip(), val.strip(), block, off
            if delim[0] == "}" and stack:
                stack.pop()
        start = end + 1


def radius_tokens(expr: str):
    """拆出一个圆角值表达式里的数值：简写可带 1-4 个值。"""
    for tok in expr.split():
        tok = tok.strip().rstrip(",")
        if not tok:
            continue
        if tok.endswith("%"):
            yield tok, None  # 正圆/胶囊，不按 px 判定
            continue
        try:
            yield tok, float(tok.rstrip("px"))
        except ValueError:
            continue


def selector_parts(selector: str):
    return [part.strip() for part in selector.split(",")]


OVERLAY_RE = re.compile(
    r"@define-color\s+(idle|subtle|hover|field|strong|checked|press|indicator)"
    r"(?:_color)?\s+alpha\(\s*@[\w-]+\s*,\s*([0-9.]+)\s*\)"
)
# 选择器 → 必须等于令牌值的 min-* 几何（px）。
GTK_GEOM = {
    ("scale slider", "min-height"): "slider_knob",
    ("scale slider", "min-width"): "slider_knob",
    ("scale trough", "min-height"): "slider_groove",
    ("scale.vertical trough", "min-width"): "slider_groove",
    ("switch", "min-width"): "switch_width",
    ("switch", "min-height"): "switch_height",
    ("switch slider", "min-width"): "switch_knob",
    ("switch slider", "min-height"): "switch_knob",
    ("entry", "min-height"): "field_height",
    ("combobox button.combo", "min-height"): "field_height",
    ("spinbutton:not(.vertical)", "min-height"): "field_height",
    ("dropdown > button", "min-height"): "field_height",
    ("button", "min-height"): "button_height",
    ("progressbar trough", "min-height"): "slider_groove",
    ("progressbar > trough > progress", "min-height"): "slider_groove",
    ("progressbar progress", "min-height"): "slider_groove",
    ("headerbar progressbar trough", "min-height"): "slider_groove",
    (".primary-toolbar progressbar trough", "min-height"): "slider_groove",
}


def check_gtk_geometry(text, decls, rel, sub, overlay, controls, failures):
    found_levels = set()
    for m in OVERLAY_RE.finditer(text):
        level, alpha = m.group(1), float(m.group(2))
        found_levels.add(level)
        if level in overlay and abs(alpha - overlay[level]) > 1e-6:
            ln = text.count("\n", 0, m.start()) + 1
            failures.append(
                f"{rel}:{ln} {level}_color α={alpha:g} 与"
                f" overlay.{level}={overlay[level]} 不一致"
            )
    # 完整控件样式表（含 entry 规则）必须声明四个核心叠加面；
    # window-controls/gtk4-compat 这类片段不强制。
    if re.search(r"^entry\s*\{", text, re.M):
        for level in ("idle", "field", "strong", "checked"):
            if level not in found_levels:
                failures.append(
                    f"{rel} 缺 @define-color {level}_color"
                    f" alpha(<前景色>, {overlay.get(level)})"
                )
    for selector, prop, val, _block, off in decls:
        # 按钮胶囊半径必须恰为 button_radius（集合成员检查不够：
        # 4/6px 也在令牌集合内，但会把胶囊压成圆角矩形）。
        if (selector, prop) == ("button", "border-radius") and "button_radius" in controls:
            if val.rstrip("px") != str(controls["button_radius"]):
                ln = text.count("\n", 0, off) + 1
                failures.append(
                    f"{rel}:{ln} button border-radius={val}"
                    f" 与 controls.button_radius={controls['button_radius']}px 不一致"
                )
        want = GTK_GEOM.get((selector, prop))
        if want is None or want not in controls:
            continue
        try:
            num = float(val.rstrip("px"))
        except ValueError:
            continue
        # GTK3 的 min-height 是内容高，总高还要加上下 padding/边框；
        # GTK4 的 min-height 含边框与内边距，直接比令牌。
        if sub == "gtk-3.0" and want in ("field_height", "button_height"):
            num += _vertical_extras(text, _block)
        if num != controls[want]:
            ln = text.count("\n", 0, off) + 1
            failures.append(
                f"{rel}:{ln} {selector} {prop}={val} 与"
                f" controls.{want}={controls[want]}px 不一致"
            )


def main() -> int:
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    want_stats = "--stats" in sys.argv[1:]
    root = Path(args[0]) if args else Path(__file__).resolve().parent.parent
    tokens = tomllib.loads((root / "spec" / "tokens.toml").read_text())
    controls = tokens.get("controls", {})
    # [radius] 下除令牌外还有 exempt/outline 子表，只取整数项。
    allowed_radii = {v for v in tokens["radius"].values() if isinstance(v, int)}
    exempt = tokens["radius"].get("exempt", {})
    outline_offset_default = tokens["radius"].get("outline", {}).get("offset", 0)
    failures = []
    geometry_failures = []
    # 目录缺失会让 GTK 检查整段静默跳过（改名事故），必须显式报错。
    for theme in THEME_DIRS:
        if not (root / GTK_PKG / theme).is_dir():
            failures.append(f"{GTK_PKG / theme} 不存在：THEME_DIRS 与实际目录漂移")
    stats = {"short": 0, "long": 0, "outline": 0, "ok": 0, "zero": 0, "pct": 0, "drift": 0}

    hex_re = re.compile(r"(?<![\w-])#[0-9a-fA-F]{3,8}\b")
    rgb_re = re.compile(r"(?<![\w-])rgba?\(")
    gtk4_deprecated_props = ("-gtk-outline-radius", "-gtk-icon-source", "-gtk-gradient")

    # 1b. GTK 卫生契约：nosd-dark/index.theme 与暗色 CSS 逐字节同源
    dark_index = root / GTK_PKG / "nosd-dark" / "index.theme"
    if not dark_index.is_file():
        failures.append(f"{dark_index.relative_to(root)} 不存在")
    elif not re.search(r"^GtkTheme\s*=\s*nosd-dark\s*$", dark_index.read_text(errors="replace"), re.M):
        failures.append(f"{dark_index.relative_to(root)} GtkTheme 必须为 nosd-dark")

    for sub in GTK_SUBDIRS:
        dark_pair_files = [
            root / GTK_PKG / "nosd" / sub / "gtk-dark.css",
            root / GTK_PKG / "nosd-dark" / sub / "gtk.css",
            root / GTK_PKG / "nosd-dark" / sub / "gtk-dark.css",
        ]
        missing_dark = [p for p in dark_pair_files if not p.is_file()]
        if missing_dark:
            for p in missing_dark:
                failures.append(f"{p.relative_to(root)} 不存在")
        else:
            ref_bytes = dark_pair_files[0].read_bytes()
            for p in dark_pair_files[1:]:
                if p.read_bytes() != ref_bytes:
                    failures.append(
                        f"{p.relative_to(root)} 与 {dark_pair_files[0].relative_to(root)} 未逐字节一致"
                    )

    for theme in THEME_DIRS:
        for sub in GTK_SUBDIRS:
            css_dir = root / GTK_PKG / theme / sub
            if not css_dir.is_dir():
                continue
            for css in sorted(css_dir.rglob("*.css")):
                raw = css.read_text(errors="replace")
                text = strip_comments(raw)
                rel = css.relative_to(root)
                # 先收集本文件的声明，才能按规则取 outline-offset。
                decls = list(iter_decls(text))
                check_gtk_geometry(text, decls, rel, sub, tokens.get("overlay", {}), controls, geometry_failures)

                if sub == "gtk-4.0":
                    for bad_prop in gtk4_deprecated_props:
                        if bad_prop in text:
                            failures.append(f"{rel} 含已废弃的 GTK3 属性 {bad_prop}")

                def px(expr: str) -> float:
                    try:
                        return float(expr.strip().rstrip("px"))
                    except ValueError:
                        return 0.0

                offsets = {
                    block: px(val) for _, prop, val, block, _ in decls if prop == "outline-offset"
                }

                def lineno(off: int) -> int:
                    return text.count("\n", 0, off) + 1

                pill_tok = f"{controls['button_radius']}px" if "button_radius" in controls else None
                linked_pill_re = re.compile(r"^(?:box)?\.linked\s*>\s*button:not\(\.combo\):(?:first|last|only)-child$")

                def exempted(selector: str, tok: str) -> bool:
                    # 精确匹配或明确受控的 pill 选择器，不做宽松子串放行。
                    parts = selector_parts(selector)
                    if pill_tok and tok == pill_tok:
                        if any(p in ("button", "button.pill") or linked_pill_re.match(p) for p in parts):
                            return True
                    return any(
                        rule.get("radius") == tok and key in parts
                        for key, rule in exempt.items()
                    )

                for selector, prop, val, block, off in decls:
                    if prop == "border-radius" or prop in LONG_PROPS:
                        stats["short" if prop == "border-radius" else "long"] += 1
                        for tok, num in radius_tokens(val):
                            if num is None:
                                stats["pct"] += 1
                            elif num == 0:
                                stats["zero"] += 1
                            elif num in allowed_radii or exempted(selector, tok):
                                stats["ok"] += 1
                            else:
                                stats["drift"] += 1
                                failures.append(
                                    f"{rel}:{lineno(off)} {prop} {tok} 不在令牌集合 {sorted(allowed_radii)}"
                                )
                                break
                    elif prop == OUTLINE_PROP:
                        stats["outline"] += 1
                        for tok, num in radius_tokens(val):
                            if num is None:
                                stats["pct"] += 1
                                continue
                            offset = offsets.get(block, outline_offset_default)
                            shape = num - offset
                            if shape == 0 or shape in allowed_radii or exempted(selector, tok):
                                stats["ok"] += 1
                            else:
                                stats["drift"] += 1
                                failures.append(
                                    f"{rel}:{lineno(off)} {prop} {tok} 与形状半径不自洽"
                                    f"（{tok} - outline-offset {offset:g} = {shape:g}，"
                                    f"应落在 {sorted(allowed_radii)} 或 0）"
                                )
                                break

                # 硬编码颜色：@define-color 行允许字面值（默认值声明），其余行不允许 hex 或 rgb/rgba。
                for lineno_, line in enumerate(strip_comments(raw).splitlines(), 1):
                    stripped = line.strip()
                    if "@define-color" in stripped or not stripped:
                        continue
                    cleaned = re.sub(r"url\([^)]*\)", "", stripped)
                    m_hex = hex_re.search(cleaned)
                    if m_hex:
                        failures.append(
                            f"{rel}:{lineno_} 硬编码颜色 {m_hex.group(0)}（须走 @define-color）"
                        )
                        continue
                    m_rgb = rgb_re.search(cleaned)
                    if m_rgb:
                        failures.append(
                            f"{rel}:{lineno_} 硬编码 rgb/rgba 颜色（须走 @define-color）"
                        )

    # 3. St 目录（cinnamon / gnome-shell）不得出现 @xxx 颜色引用
    at_re = re.compile(r"@([\w-]+)")
    for theme in THEME_DIRS:
        for sub in ST_SUBDIRS:
            css_dir = root / GTK_PKG / theme / sub
            if not css_dir.is_dir():
                continue
            for css in sorted(css_dir.rglob("*.css")):
                raw = css.read_text(errors="replace")
                # 注释里提到 @define-color 是说明文字，不算引用。
                for lineno_, line in enumerate(strip_comments(raw).splitlines(), 1):
                    cleaned = re.sub(r"url\([^)]*\)", "", line)
                    for m in at_re.finditer(cleaned):
                        name = m.group(1).lower()
                        if name in AT_RULE_ALLOW:
                            continue
                        failures.append(
                            f"{css.relative_to(root)}:{lineno_} St 不支持 @{m.group(1)}"
                            f"（只能用 at-rule；accent 走 @import 注入）"
                        )
                        break

    # 4. Kvantum 全 4 套配对：禁止旧 Colloid/KvLibadwaita 残留 + [GeneralColors] 28 角色 + [%General] 几何
    for legacy in (
        root / KVANTUM_PKG / "KvLibadwaita",
        root / SHELL_PKG / "Assets" / "Templates" / "kvantum-colloid.svg",
        root / SHELL_PKG / "Assets" / "Templates" / "kvantum-colloid.kvconfig",
    ):
        if legacy.exists():
            failures.append(f"{legacy.relative_to(root)} 为废弃的 Colloid/KvLibadwaita 残留文件，应清理")

    kv_pairs = [
        (root / KVANTUM_PKG / "nosd" / "nosd.kvconfig", root / KVANTUM_PKG / "nosd" / "nosd.svg"),
        (root / KVANTUM_PKG / "nosd" / "nosdDark.kvconfig", root / KVANTUM_PKG / "nosd" / "nosdDark.svg"),
        (root / SHELL_PKG / "Assets" / "Templates" / "kvantum-nosd.kvconfig", root / SHELL_PKG / "Assets" / "Templates" / "kvantum-nosd.svg"),
        (root / SHELL_PKG / "Assets" / "Templates" / "kvantum-nosd-dark.kvconfig", root / SHELL_PKG / "Assets" / "Templates" / "kvantum-nosd-dark.svg"),
    ]
    sc_sem = tokens.get("spacing", {}).get("semantic", {})
    kv_geom_expected = {
        "scroll_width": str(controls["scroll_width"]),
        "slider_width": str(controls["slider_groove"]),
        "check_size": str(controls["check_size"]),
        "progressbar_thickness": str(controls["slider_groove"]),
        "layout_spacing": str(sc_sem["gap_row"]),
        "layout_margin": str(sc_sem["pad_panel"]),
        "spin_button_width": str(controls["head_height"]),
    }

    placeholder_re = re.compile(r"\{\{[^}]*\}\}")
    url_ref_re = re.compile(r"url\(#([^)]+)\)")
    href_ref_re = re.compile(r'xlink:href="#([^"]+)"')

    for kvcfg, svg in kv_pairs:
        if not kvcfg.exists():
            failures.append(f"{kvcfg.relative_to(root)} 不存在")
        else:
            text = kvcfg.read_text()
            rel = kvcfg.relative_to(root)
            if "[GeneralColors]" not in text:
                failures.append(
                    f"{rel} 缺少 [GeneralColors] 节：Kvantum 只填出现过的角色，"
                    f"缺失项回落到 Qt 默认调色板（Window #efefef）"
                )
            else:
                block = text.split("[GeneralColors]", 1)[1].split("\n[", 1)[0]
                present = set(re.findall(r"^([a-z.]+)\.color\s*=", block, re.M))
                missing = GENERAL_COLOR_ROLES - present
                if missing:
                    failures.append(
                        f"{rel} 的 [GeneralColors] 缺角色：" + ", ".join(sorted(missing))
                    )
            if "[%General]" not in text:
                failures.append(f"{rel} 缺少 [%General] 节")
            else:
                gblock = text.split("[%General]", 1)[1].split("\n[", 1)[0]
                for gkey, want_val in kv_geom_expected.items():
                    gm = re.search(rf"^{re.escape(gkey)}\s*=\s*(.+)$", gblock, re.M)
                    if not gm:
                        failures.append(f"{rel} [%General] 缺少 {gkey}")
                    elif gm.group(1).strip() != want_val:
                        failures.append(
                            f"{rel} [%General] {gkey}={gm.group(1).strip()} 与令牌期望 {want_val} 不一致"
                        )

        rel_svg = svg.relative_to(root)
        if not svg.exists():
            failures.append(f"{rel_svg} 不存在")
        else:
            raw_svg = svg.read_text(errors="replace")
            body = placeholder_re.sub("#123456", raw_svg)
            try:
                svg_root = ET.fromstring(body)
            except ET.ParseError as e:
                failures.append(
                    f"{rel_svg} XML 解析失败：{e}"
                    "（QSvgRenderer 会拒载整图，Kvantum 全部回落内置默认主题）"
                )
            else:
                svg_ids = {el.attrib["id"] for el in svg_root.iter() if "id" in el.attrib}
                refs = set(url_ref_re.findall(raw_svg)) | set(href_ref_re.findall(raw_svg))
                broken = sorted(refs - svg_ids)
                if broken:
                    failures.append(f"{rel_svg} 存在断裂内部引用：{', '.join(broken[:8])}")

    # 5. nosdshell Style.qml：半径、4px 间距阶梯、控件几何 与 tokens.toml 一致
    style_qml = root / SHELL_PKG / "Commons" / "Style.qml"
    if not style_qml.exists():
        failures.append(f"{style_qml.relative_to(root)} 不存在")
    else:
        style = style_qml.read_text()
        mapping = {
            "radiusXS": "radiusRow",
            "radiusS": "radiusItem",
            "radiusM": "radiusPopup",
            "radiusL": "radiusWindow",
            "radiusRow": "radiusRow",
            "radiusItem": "radiusItem",
            "radiusPopup": "radiusPopup",
            "radiusWindow": "radiusWindow",
        }
        for prop, token in mapping.items():
            m = re.search(rf"(?:readonly\s+)?property\s+int\s+{prop}\s*:\s*Math\.round\((\d+)\s*\*", style)
            if not m:
                failures.append(f"Style.qml 未找到 {prop}")
            elif int(m.group(1)) != tokens["radius"][token]:
                failures.append(f"Style.qml {prop}={m.group(1)} 与 radius.{token}={tokens['radius'][token]} 不一致")
        m = re.search(r"(?:readonly\s+)?property\s+int\s+radiusPill\s*:\s*(\d+)", style)
        if not m:
            failures.append("Style.qml 未找到 radiusPill")
        elif "button_radius" in controls and int(m.group(1)) != controls["button_radius"]:
            failures.append(
                f"Style.qml radiusPill={m.group(1)} 与 controls.button_radius={controls['button_radius']} 不一致"
            )

        # 4px 间距阶梯 + 微步进
        sp_micro = tokens.get("spacing", {}).get("micro", {})
        sp_scale = tokens.get("spacing", {}).get("scale", {})
        for scale_key, val in sp_scale.items():
            if val % 4 != 0:
                failures.append(f"spec/tokens.toml spacing.scale.{scale_key}={val} 非 4px 倍数")
        margin_map = {
            "marginXXXS": sp_micro.get("hairline"),
            "marginXXS": sp_micro.get("micro"),
            "marginXS": sp_scale.get("space1"),
            "marginS": sp_scale.get("space2"),
            "marginM": sp_scale.get("space3"),
            "marginL": sp_scale.get("space4"),
            "marginXL": sp_scale.get("space6"),
            "marginXXL": sp_scale.get("space8"),
        }
        for prop, want_val in margin_map.items():
            if want_val is None:
                continue
            m = re.search(rf"(?:readonly\s+)?property\s+int\s+{prop}\s*:\s*Math\.round\((\d+)\s*\*", style)
            if not m:
                failures.append(f"Style.qml 未找到 {prop}")
            elif int(m.group(1)) != want_val:
                failures.append(f"Style.qml {prop}={m.group(1)} 与 spacing={want_val} 不一致")

        # 5b. Deepin.json 与 Colors.qml 色彩/禁用态透明度一致性
        deepin_json = root / SHELL_PKG / "Assets" / "ColorScheme" / "Deepin" / "Deepin.json"
        if not deepin_json.is_file():
            failures.append(f"{deepin_json.relative_to(root)} 不存在")
        else:
            dj = json.loads(deepin_json.read_text())
            role_map = {
                "primary": "mPrimary",
                "on_primary": "mOnPrimary",
                "tertiary": "mTertiary",
                "error": "mError",
                "on_error": "mOnError",
                "surface": "mSurface",
                "on_surface": "mOnSurface",
                "on_surface_variant": "mOnSurfaceVariant",
                "shadow": "mShadow",
            }
            for dm in ("dark", "light"):
                tcol = tokens.get("color", {}).get(dm, {})
                dcol = dj.get(dm, {})
                for tk, dk in role_map.items():
                    if tk in tcol and dk in dcol and tcol[tk].lower() != dcol[dk].lower():
                        failures.append(
                            f"Deepin.json {dm}.{dk}={dcol[dk]} 与 tokens.color.{dm}.{tk}={tcol[tk]} 不一致"
                        )
        colors_qml = root / SHELL_PKG / "Commons" / "Colors.qml"
        if colors_qml.is_file():
            ctext = colors_qml.read_text()
            st_tok = tokens.get("color", {}).get("static", {})
            m_dis = re.search(r"readonly\s+property\s+real\s+disabledOpacity\s*:\s*([0-9.]+)", ctext)
            if m_dis and "disabled_alpha" in st_tok and abs(float(m_dis.group(1)) - float(st_tok["disabled_alpha"])) > 1e-6:
                failures.append(
                    f"Colors.qml disabledOpacity={m_dis.group(1)} 与 static.disabled_alpha={st_tok['disabled_alpha']} 不一致"
                )
            m_att = re.search(r'readonly\s+property\s+color\s+attention\s*:\s*"(#[0-9a-fA-F]+)"', ctext)
            want_warn = tokens.get("color", {}).get("dark", {}).get("warning")
            if m_att and want_warn and m_att.group(1).lower() != want_warn.lower():
                failures.append(f"Colors.qml attention={m_att.group(1)} 与 color.dark.warning={want_warn} 不一致")
            m_pos = re.search(r'readonly\s+property\s+color\s+positive\s*:\s*shellIsDark\s*\?\s*"(#[0-9a-fA-F]+)"\s*:\s*"(#[0-9a-fA-F]+)"', ctext)
            want_pos_d = tokens.get("color", {}).get("dark", {}).get("positive")
            want_pos_l = tokens.get("color", {}).get("light", {}).get("positive")
            if m_pos:
                if want_pos_d and m_pos.group(1).lower() != want_pos_d.lower():
                    failures.append(f"Colors.qml positive(dark)={m_pos.group(1)} 与 color.dark.positive={want_pos_d} 不一致")
                if want_pos_l and m_pos.group(2).lower() != want_pos_l.lower():
                    failures.append(f"Colors.qml positive(light)={m_pos.group(2)} 与 color.light.positive={want_pos_l} 不一致")

    # 8. [overlay] 梯级 ↔ GTK 叠加面 @define-color 的 α；
    #    [controls] 控件几何 ↔ GTK 控件尺寸 / kvconfig / Style.qml。
    overlay = tokens.get("overlay", {})
    # 7b. shell GTK 模板（审计/真机渲染的真正来源）叠加梯必须是 alpha 相对形式。
    #     模板 define 在运行时覆盖主题包静态 define；若烘焙成 overlay_* 实色，
    #     滑槽(strong)与设置行卡(strong)同值→滑槽隐形（DESIGN §8.1 要求 GTK 用
    #     alpha(前景色,α)）。overlay_re 只匹配 alpha 形式，烘焙实色会判缺项。
    for tpl_name in ("gtk3.css", "gtk4.css"):
        tpl = root / SHELL_PKG / "Assets" / "Templates" / tpl_name
        if not tpl.exists():
            failures.append(f"{tpl.relative_to(root)} 不存在")
            continue
        ttext = strip_comments(tpl.read_text(errors="replace"))
        trel = tpl.relative_to(root)
        tlevels = {}
        for m in OVERLAY_RE.finditer(ttext):
            level, alpha = m.group(1), float(m.group(2))
            tlevels[level] = alpha
            if level in overlay and abs(alpha - overlay[level]) > 1e-6:
                failures.append(
                    f"{trel} {level}_color α={alpha:g} 与"
                    f" overlay.{level}={overlay[level]} 不一致"
                )
        for level in ("idle", "field", "strong", "checked", "press"):
            if level not in tlevels:
                failures.append(
                    f"{trel} 缺 @define-color {level}_color"
                    f" alpha(<前景色>, {overlay.get(level)})"
                    "（GTK 叠加梯须 alpha 相对形式，不得烘焙实色）"
                )
    failures.extend(geometry_failures)
    # Style.qml 侧控件几何（沿用 #5 的 Math.round(N * 缩放) 形式）
    if style_qml.exists():
        style = style_qml.read_text()
        for prop, token in (
            ("switchWidth", "switch_width"),
            ("switchHeight", "switch_height"),
            ("settingsFieldHeight", "field_height"),
            ("settingsFieldWidth", "field_width"),
            ("detailRowHeight", "row_height"),
        ):
            m = re.search(rf"(?:readonly\s+)?property\s+(?:int|real)\s+{prop}\s*:\s*Math\.round\((\d+)", style)
            if m and token in controls and int(m.group(1)) != controls[token]:
                failures.append(
                    f"Style.qml {prop}={m.group(1)} 与 controls.{token}={controls[token]} 不一致"
                )

    # 9. 单一生成器漂移检查（spec/tokens.toml <-> GTK/Kvantum 派生文件）
    gen_script = root / "tools" / "gen-themes.py"
    if gen_script.is_file():
        gr = subprocess.run([sys.executable, str(gen_script), "--check"], capture_output=True, text=True)
        if gr.returncode != 0:
            failures.append(
                "gen-themes.py --check 失败：" + (gr.stdout.strip() or gr.stderr.strip())
            )

    if want_stats:
        print(
            "radius 统计："
            f"简写 {stats['short']} 条 / 长写 {stats['long']} 条 / outline {stats['outline']} 条"
        )
        print(
            f"  合令牌 {stats['ok']} · 零值 {stats['zero']} · 百分比 {stats['pct']}"
            f" · 漂移 {stats['drift']}"
        )

    if failures:
        print(f"check-tokens: {len(failures)} 处漂移")
        for f in failures:
            print(" -", f)
        return 1
    print("check-tokens: 全部一致")
    return 0


if __name__ == "__main__":
    sys.exit(main())

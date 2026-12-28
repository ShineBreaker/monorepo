<div align="center">

![header](../../../../../docs/nosd/gtk-theme/img/header.png)

# nosd-gtk-theme

### GTK 2/3/4 (and libadwaita) themes in the nosDshell visual language, sharing one token source with nosDshell

[简体中文](README.zh_CN.md) · [Changelog](CHANGELOG.md) · [Design spec](../../../../../docs/nosd/shell/DESIGN.md)

[![License](https://img.shields.io/badge/license-GPL--3.0-red?style=for-the-badge)](LICENSE)
[![GTK](https://img.shields.io/badge/GTK-2%20%7C%203%20%7C%204-blue?style=for-the-badge)](https://www.gtk.org)
[![Kvantum](https://img.shields.io/badge/Qt-Kvantum-purple?style=for-the-badge)](https://github.com/tsujan/Kvantum)

</div>

---

## Overview

**nosd-gtk-theme** is the appearance package for the [nosDshell](../../README.md) desktop. It brings the unified nosDshell (DDE 15 + 4 px Gestalt token system) visual language to GTK 2/3/4 and libadwaita apps: a pair of GTK themes (`nosd` light, `nosd-dark` dark). The Kvantum Qt theme is a sibling component, [`nosd-kvantum-theme`](../nosd-kvantum-theme).

The GTK 3 and GTK 4 stylesheets are generated directly from [`spec/tokens.toml`](../../spec/tokens.toml) and [`tools/theme-src/gtk/`](../../tools/theme-src/gtk) by [`tools/gen-themes.py`](../../tools/gen-themes.py): every colour routes through `@define-color` (and GTK4/libadwaita `:root` CSS custom properties), every radius, control height (`32 px` pills/fields, `40×20` switches, `2 px` grooves, `16×16` checks), overlay alpha, and spacing value shares the exact tokens as nosDshell and `nosd-kvantum-theme`.

The package carries no colour-extraction logic of its own. Light/dark switching and wallpaper-derived palettes belong to nosDshell, which renders the current palette into an override layer and into template output; the theme's job is to put those colours in the right places.

---

## What's inside

| Path | Contents | Consumed by |
| --- | --- | --- |
| `nosd/` | GTK 2/3/4 light theme, plus Cinnamon, GNOME Shell, Metacity, Unity and Xfwm4 skins | GTK apps, Cinnamon, GNOME Shell |
| `nosd-dark/` | Same, dark variant | Same |

---

## Installation

### Distribution packages

Debian/Ubuntu:

```bash
sudo apt install ./nosd-gtk-theme_0.2.0-2_all.deb
```

Fedora/RHEL:

```bash
sudo rpm -i nosd-gtk-theme-0.2.0-1.noarch.rpm
```

Arch:

```bash
makepkg -si   # run inside arch/
```

All three packages provide `nosd-app-themes` under their own package names. Their file layout: `/usr/share/themes/{nosd,nosd-dark}`.

### From source

```bash
git clone https://github.com/ShineBreaker/monorepo
cd monorepo/apps/linux/nosd/packages/nosd-gtk-theme
sudo make install        # installs to /usr
```

To install into your home directory instead (no root):

```bash
make install-user        # installs to ~/.local
```

**`install-user` is not a convenience shortcut for `install`; it is the only way accent propagation works on Cinnamon and GNOME Shell.** The override file has to be written inside the user theme directory, where the generator has permission to write. With a system-wide install those two desktops fall back to the static accent; every other GTK app is unaffected.

### Enabling the theme

GTK apps read `gtk-theme-name`. Add it to both `~/.config/gtk-3.0/settings.ini` and `~/.config/gtk-4.0/settings.ini`:

```ini
[Settings]
gtk-theme-name=nosd
```

For dark, use `nosd-dark`, or keep `gtk-application-prefer-dark-theme=1` and let apps pick the variant themselves.

Qt apps use the sibling [`nosd-kvantum-theme`](../nosd-kvantum-theme) component: install it, set `style=kvantum` in `~/.config/qt5ct/qt5ct.conf` and `~/.config/qt6ct/qt6ct.conf`, then `theme=nosd` (or `theme=nosdDark` for dark mode) in `~/.config/Kvantum/kvantum.kvconfig`.

### Dependencies

| Component | Required | Notes |
| --- | --- | --- |
| GTK 3 / GTK 4 | Yes | The bulk of the theme |
| `gtk-engine-murrine` | Optional | Drawing engine for the GTK 2 theme |
| `kvantum` | Optional | Via the sibling nosd-kvantum-theme component |

---

## How accent colours propagate

Colours reach the theme through two paths, and neither requires editing files in this repository.

**GTK override layer.** nosDshell renders `~/.config/gtk-3.0/nosd.css` and `~/.config/gtk-4.0/nosd.css` from its [`gtk3.css`](../nosdshell/Assets/Templates/gtk3.css) and [`gtk4.css`](../nosdshell/Assets/Templates/gtk4.css) templates, redefining semantic `@define-color` roles and GTK4/libadwaita `:root` `--*-color` custom properties. Because GTK's cascade picks later declarations, the static theme defaults follow wallpaper palettes and `--accent-override` wholesale.

The contract the theme upholds: every colour goes through `@define-color` / `:root` CSS variables, and literal values appear only in the defaults block at the top of each file. As long as the override layer redefines those same variable names, every widget colour in both variants follows — no per-selector edits needed.

**Kvantum templates.** Handled by [`nosd-kvantum-theme`](../nosd-kvantum-theme): nosDshell substitutes the active palette into `kvantum-nosd.{svg,kvconfig}` and `kvantum-nosd-dark.{svg,kvconfig}`, writing both `nosd` and `nosdDark` to `~/.config/Kvantum/nosd/`.

**Cinnamon and GNOME Shell.** Their CSS engine (St) does not understand `@define-color` — a variable there causes the whole declaration to be dropped. So their skin files end with `@import url("nosd-accent.css");`, pulling in an override file that nosDshell writes with the current accent. Without nosDshell that file contains only comments and the theme keeps its static accent.

---

## Shape tokens and validation

The authoritative source for spacing, radii, hairlines, overlays, and widget geometry is nosDshell's [`docs/nosd/shell/DESIGN.md`](../../../../../docs/nosd/shell/DESIGN.md) §1 and §8. [`spec/tokens.toml`](../../spec/tokens.toml) restates those values in machine-readable form, [`tools/gen-themes.py`](../../tools/gen-themes.py) generates all GTK3, GTK4, and Kvantum outputs, and [`tools/check-tokens.py`](../../tools/check-tokens.py) checks for drift across all implementations:

```bash
make check
# equivalent to python3 ../../tools/check-tokens.py ../..
```

What it verifies:

- that `border-radius` in GTK3 & GTK4 CSS stays within the canonical token set `{0, 2, 4, 6, 8, 12}` (with controlled exemptions for `16 px` pill buttons and `10 px` switches), covering longhand properties and exact control geometry;
- that no colour literal appears anywhere in the GTK CSS outside `@define-color`, and no deprecated GTK3 properties appear in `gtk-4.0/*.css`;
- that Kvantum `.kvconfig` files supply all 28 `[GeneralColors]` roles and token-matched `[%General]` metrics, and SVG files parse cleanly with zero broken internal references;
- that Cinnamon / GNOME Shell skins contain no `@` colour references (St cannot parse them), and generated files match `tools/gen-themes.py --check`.

The current baseline is zero findings. When changing a token, edit `docs/nosd/shell/DESIGN.md` → `spec/tokens.toml` → run `python3 tools/gen-themes.py` (alongside Shell `Style.qml`/`Colors.qml`) and verify with `make check`.

---

## Known limitations

- **GTK 2 is statically coloured.** `gtkrc` has no colour variables, so neither dark mode nor accent propagation reaches it. The GTK 2 theme is kept for compatibility only.
- **Qt 5 depends on distribution packaging.** If the distribution does not ship Kvantum's Qt5 plugin, Qt5 apps cannot use this theme.
- **System-wide Cinnamon / GNOME Shell installs are static.** Use `make install-user` when you want accent propagation there.
- **CSD window corners need a compositor.** Without one, GTK degrades to square, solid-coloured frames. That is GTK behaviour, not a theme defect.

---

## Development

```bash
make install-user        # install to ~/.local for quick iteration
make check               # token consistency check
./build-deb -d           # build the deb (-c cleans up)
```

Acceptance screenshots live in `screenshots/`; design decisions and working notes live in `docs/nosd/gtk-theme/`:

| Document | Contents |
| --- | --- |
| [`docs/nosd/gtk-theme/kvantum-convergence-map.md`](../../../../../docs/nosd/gtk-theme/kvantum-convergence-map.md) | Item-by-item mapping from Kvantum to nosd GTK |
| [`docs/nosd/gtk-theme/shell-accent-scheme.md`](../../../../../docs/nosd/gtk-theme/shell-accent-scheme.md) | Cinnamon / GNOME Shell accent scheme and measurements |
| [`docs/nosd/gtk-theme/shell-accent-decision.md`](../../../../../docs/nosd/gtk-theme/shell-accent-decision.md) | Trade-offs behind that scheme |
| [`docs/nosd/gtk-theme/radius-notes.md`](../../../../../docs/nosd/gtk-theme/radius-notes.md) | Upstream research behind the radius tokens |
| [`docs/nosd/gtk-theme/packaging-release-checklist.md`](../../../../../docs/nosd/gtk-theme/packaging-release-checklist.md) | Packaging and release checklist |

---

## License

Distributed under the [GPL-3.0-or-later](LICENSE).

## Credits

- **[GXDE-OS](https://github.com/GXDE-OS)** — historic base assets (GTK 2 / WM themes) and DDE 15 design reference.
- **[deepin / DDE 15](https://www.deepin.org)** — the original authors of this visual language.
- **[Kvantum](https://github.com/tsujan/Kvantum)** — the Qt widget theme engine used by the sibling `nosd-kvantum-theme`.

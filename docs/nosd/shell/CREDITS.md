# Credits

nosDshell builds on the following projects and assets.

## Design reference and artwork

- [GXDE-OS](https://github.com/GXDE-OS): the community-maintained continuation of the DDE 15 desktop. Layout measurements, interaction rules, and visual tokens are derived from its source code.
- [deepin / UnionTech](https://www.deepin.org/): creators of the original DDE 15 design language. `Assets/Wallpaper/deepin15-desktop.jpg` is the deepin 15 default wallpaper, licensed under CC-BY-3.0 (see the `.license` file next to it).

## Core framework

- [Quickshell](https://github.com/outfoxxed/quickshell): the Qt/QML Wayland shell toolkit that runs nosDshell.
- [Noctalia](https://github.com/noctalia-dev/noctalia-shell): the upstream Wayland shell (MIT) from which nosDshell is forked, providing the service layer, settings pipeline, widget system, and plugin architecture.

## Runtime dependencies

Every external tool is optional. When a tool is not installed, only the feature that uses it is disabled.

### System integration

- [ddcutil](https://www.ddcutil.com/): external monitor brightness control over DDC/CI
- [wlsunset](https://sr.ht/~kennylevinsen/wlsunset/): night light color temperature filter
- [power-profiles-daemon](https://gitlab.freedesktop.org/upower/power-profiles-daemon): system power profile switching (D-Bus service)
- [udisks](https://github.com/storaged-project/udisks): removable drive mounting and power-off over D-Bus (UDisks2 service) for the built-in USB drive manager

### Utilities

- [fastfetch](https://github.com/fastfetch-cli/fastfetch): hardware and OS summary on the About page
- [khal](https://github.com/pimutils/khal): Khal calendar backend for the calendar domain

### Historical tools

nosDshell used to shell out to these CLIs. Their work now happens in `nosd-daemon`'s native domains, so they stay credited for the earlier integration instead of being listed as current dependencies.

- [brightnessctl](https://github.com/Hummer12007/brightnessctl): internal display backlight control — now read from sysfs in the daemon's hardware domain
- [wl-clipboard](https://github.com/bugaevc/wl-clipboard): Wayland clipboard read and write utilities — replaced by the native Wayland data-control clipboard
- [cliphist](https://github.com/sentriz/cliphist): Wayland clipboard history storage — now the daemon's clipboard domain
- [Cava](https://github.com/karlstav/cava): real-time audio spectrum analysis — replaced by the native Pulse spectrum engine
- `udisksctl` CLI: the USB drive manager now talks to UDisks2 over D-Bus

## Icons

- [Tabler Icons](https://tabler.io/icons): interface glyph set
- [Papirus](https://github.com/PapirusDevelopmentTeam/papirus-icon-theme): monochrome `*-symbolic` module icons for the settings navigation rail, module grid and module headers — resolved from the user's icon theme at runtime, with bundled copies under `Assets/Nav/` as the fallback (GPL-3.0, provenance in `Assets/Nav/README.md`)

## Audio assets

- [Universfield on Pixabay](https://pixabay.com/users/universfield-28281460/): notification sound
- [DrNI on Freesound](https://freesound.org/people/DrNI/sounds/34562/): timer alarm sound
- [Lucas McCallister on Freesound](http://www.freesound.org/samplesViewSingle.php?id=67091): volume feedback sound

## Thanks

- The Wayland community.
- The Niri and Sway teams, whose compositors nosDshell supports.
- Historically nosDshell also worked with Hyprland, Scroll, Labwc, and MangoWC; thanks to their teams as well.
- Everyone who contributed to Noctalia and GXDE-OS.

## License

nosDshell is licensed under GPL-3.0. See [LICENSE](../../../apps/linux/nosd/packages/nosdshell/LICENSE).
Parts derived from upstream Noctalia remain under the MIT License. See [LICENSE-MIT](../../../apps/linux/nosd/packages/nosdshell/LICENSE-MIT).

Each dependency listed above is governed by its own license.

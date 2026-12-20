# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Versioning and release rules are documented in [docs/RELEASE.md](../../../docs/dsh-glance/RELEASE.md).

## [Unreleased]

## [1.1.0] - 2026-12-21

### Added

- Settings page: pick a base16/base24 color scheme (11 presets plus custom
  colors) with live preview; it is applied to the DSH WebUI through DSH's
  official `ctx.theme.overrideTokens` layer and adapts to light/dark mode.
- DS Bot integration: binding the desktop companion to a DS-Bot bot sends all
  quick prompts to the bot's `POST /v1/bots/{id}/messages` API, and the
  settings page shows the binding switch only when `ds-bot` is installed.
- DS Bot theme takeover (`client.dsbot.js` chunk): the chosen scheme is
  registered over DS Bot's built-in themes through `window.dshBot`, DS Bot's
  own theme/accent controls are hidden behind a one-line note that jumps to
  the Desktop Companion page, and the "DSH default" scheme restores DS Bot's
  stock DeepSeek look.
- Settings page: automatic save — switches, choices and scheme cards save
  immediately, sliders/text wait for the user to pause; no Save or Reload
  buttons, and the language change refreshes the page immediately.

### Changed

- Settings page: enum fields use DSH's own capsule dropdown (`Menu`) instead
  of a native `<select>`; the color depth is a clickable `BASE24`/`BASE16`
  badge on the selected scheme card.
- WebView: fixes the DSH dropdown popover being misplaced across sections
  under WebKitGTK.
- Idle animation: steady idle state and lower-frequency cooldown interludes.
- Plugin refresh: after the bundled plugin copy replaces the installed one,
  the already-open page is reloaded in place; the installer subprocess only
  uses the system/Guix `pnpm`, never the app-private `.local/bin` shim.
- Desktop companion: while bound to DS-Bot, the quick-prompt panel and the
  pet menu hide their New chat action, because DS-Bot owns session creation.
- License: the project moved from MIT to MITNC-1.0.

### Fixed

- Settings page: switching the interface language explicitly now refreshes
  the page immediately instead of waiting for a reload.

## [1.0.1] - 2026-12-19

First release from the `ShineBreaker/monorepo` repository. Application behavior
is identical to 1.0.0.

### Changed

- The source moved to `apps/agents/dsh-glance` in `ShineBreaker/monorepo`;
  releases are published from the monorepo and tagged `dsh-glance-v*`.
- The Guix package definition moved to the monorepo root
  (`modules/monorepo/packages/dsh-glance.scm`); it still reads the version from
  `Cargo.toml`.
- Release workflow: the CI check-out now initializes a SHA-256 repository.

### Fixed

- `justfile`: detecting Guix no longer spawns an interactive shell.

## [1.0.0] - 2026-12-18

### Added

- Native GTK4 + `gtk4-layer-shell` Wayland companion: an always-on floating badge
  and an animated desktop pet with VP9-alpha GStreamer playback, physics-based
  drag and throw, sleep mode, click reactions, multi-pet support, live status
  bubbles and Wayland input-region shaping.
- On-demand WebKitGTK 6.0 main workspace window with frosted-glass blur
  (`ext-background-effect-v1` on GTK < 4.24 and native CSS `backdrop-filter`
  on GTK >= 4.24), lazy creation, hide-on-close and idle WebKit teardown.
- DeepSeek Harness connection bridge with session state tracking, native
  status toasts, quick prompt panel, file drop to start a session, and a
  `StatusNotifierItem` tray icon.
- Zero-dependency built-in DSH settings plugin (`dsh-glance-plugin`) with the
  *Desktop Companion* settings page, live blur preview, pet picker and asset
  downloader, hot-reload configuration and automatic login sync.
- Bilingual English / 简体中文 UI, first-run five-step onboarding wizard,
  credential redaction and exclusive `0600` private config writes.
- Release engineering: native builds outside Guix on modern Linux distributions,
  `.deb`, `.rpm` and AppImage release artifacts, automated CI verification and
  tag-driven GitHub Release pipeline.
- GNU Guix package definition, desktop entry, icons and reproducible manifest.

[Unreleased]: https://github.com/ShineBreaker/monorepo/compare/dsh-glance-v1.1.0...HEAD
[1.1.0]: https://github.com/ShineBreaker/monorepo/compare/dsh-glance-v1.0.1...dsh-glance-v1.1.0
[1.0.1]: https://github.com/ShineBreaker/monorepo/compare/dsh-glance-v1.0.0...dsh-glance-v1.0.1
[1.0.0]: https://github.com/ShineBreaker/monorepo/releases/tag/dsh-glance-v1.0.0

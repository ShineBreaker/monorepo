# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Versioning and release rules are documented in [docs/RELEASE.md](../../../docs/dsh-glance/RELEASE.md).

## [Unreleased]

## [1.2.0] - 2026-12-22

### Added

- Settings page: bind DS-Bot from a dropdown fed by DS-Bot's `GET /v1/bots`
  (via the new `/api/dsh-glance/ds-bot/bots` host route), with a refresh
  action, current-value fallback and inline localized API errors; choosing a
  bot saves its id.
- Clipboard image paste: the WebKit shell reads images from the GTK clipboard
  when WebKitGTK omits image files from paste events and delivers a synthetic
  paste with the PNG file to the DSH conversation.
- Bridge: hot-reload the prompt routing when configuration changes, including
  the DS-Bot binding, default working directory and session rollover; endpoint
  discovery now honors `DS_BOT_API_ENDPOINT` and falls back across DSH home
  locations (`~/.local/share/dsh`, `~/.dsh`, `~/.ds-bot`).

### Changed

- Opening a session from a toast, the tray or `--open-session` now uses the DSH
  0.3 `ctx.uiWorkspace.openSession` SPA entry (exposed by the settings plugin
  as `window.__dshGlanceOpenSession`) instead of reloading the whole WebView;
  older DSH versions still fall back to the localStorage + reload path.
- Docs: point project guidance at the monorepo `docs/dsh-glance/` docs and
  installed DSH sources, record the host `herd restart dsh-web` service rule,
  and document the new binding and bot picker behavior.

### Fixed

- DS-Bot binding no longer silently falls back to a new native session when the
  endpoint or token is missing/invalid; quick prompts now report the specific
  localized error and configuration changes apply immediately.
- DS-Bot settings dialog: synchronize its `settings-theme` stylesheet with the
  active dsh-glance theme on theme switches and dialog reopen (DS-Bot 0.4.15
  no longer leaves the settings shell on a stale theme).
- DS-Bot binding: reject invalid local endpoints and report missing endpoints
  or tokens with actionable guidance.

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

[Unreleased]: https://github.com/ShineBreaker/monorepo/compare/dsh-glance-v1.2.0...HEAD
[1.2.0]: https://github.com/ShineBreaker/monorepo/compare/dsh-glance-v1.1.0...dsh-glance-v1.2.0
[1.1.0]: https://github.com/ShineBreaker/monorepo/compare/dsh-glance-v1.0.1...dsh-glance-v1.1.0
[1.0.1]: https://github.com/ShineBreaker/monorepo/compare/dsh-glance-v1.0.0...dsh-glance-v1.0.1
[1.0.0]: https://github.com/ShineBreaker/monorepo/releases/tag/dsh-glance-v1.0.0

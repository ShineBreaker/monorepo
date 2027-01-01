# Changelog

All notable changes to dsh-glance are documented in this file.

## [Unreleased]

## [2.0.5] - 2027-01-02

### Fixed

- Superseded connection attempts are cancelled and the page loads from the probed working address, so late login responses no longer overwrite the active session or report an error page as success.
- WebKit navigation interruptions (downloads and reload cancellations) no longer discard the working page; initial-load failures still allow retry.
- Idle policy changes now apply live, invalid config values no longer recreate the window, and duplicate launches merge with an on-demand initial page.

### Changed

- File drops read only the remaining byte budget, stream encoding through one buffer and hold the page weakly; paused-only animation styles and inherited `text-autospace` disablement cut style recalculation.

## [2.0.4] - 2027-01-01

### Fixed

- External links now open in the system default browser through GIO with a GDK launch context (xdg-activation aware), falling back to `xdg-open`, instead of the portal-only `GtkUriLauncher` path that did nothing on niri.
- Dragging files into the main window now attaches them to the current session's composer through a synthetic `Files` drop (WebKitGTK only exposed `text/uri-list` with unreadable data, so DSH never accepted the files). When no visible session composer exists, the drop is swallowed without navigating or opening the file.

## [2.0.3] - 2027-01-01

### Added

- Crash reports for Rust panics and fatal signals (SIGSEGV / SIGBUS / SIGILL / SIGFPE / SIGABRT), and always-on reports for WebKit process termination. Reports include panic backtraces or raw signal backtraces plus `/proc/self/maps`, the environment summary, and redacted recent logs; logs now persist to `dsh-glance.log` with rotation.

### Fixed

- Disabled `text-autospace` in the WebKit compatibility stylesheet: WebKitGTK 2.50.3 inserts spacing only before CJK glyphs, so CJK–Latin text such as the running timer「2分38秒」rendered as「2 分38 秒」.
- Sticky header surfaces no longer appear as opaque black blocks over the translucent shell: the DSH plugin-manager bar, expanded reasoning headers, and dsh-market sticky rows now follow the shell surface (`--dshm-sticky-bg` / `--dshm-stuck-bg`).

## [2.0.2] - 2026-12-31

### Changed

- The standalone「桌面伴侣」settings page is gone: `dsh-glance-plugin` now extends the host appearance item (`settings.general.item`, id `appearance`) so its interface-style and color-scheme controls sit right below the existing light/dark/system switches in DSH General settings and DS Bot's Appearance page.

### Fixed

- Fixed the connection-status flicker: a successful login writes `session`, and the credential file watcher used to reconnect unconditionally, looping write → reconnect → new cookie → write. It now reconnects only after the bridge gave up or needs setup.

### Removed

- DS Bot theme takeover and its `client.dsbot.js` chunk moved out of `dsh-glance-plugin`; the plugin now publishes a generic appearance snapshot (`window.__dshGlanceAppearance` / `dsh-glance:appearance`) that `bot-glance`'s `bot-glance-dsh-plugin` consumes. DS Bot is bot linking, not DSH frontend.
- The first-run plugin checklist now installs only `dsh-glance-plugin`; the DS Bot recommendation/installation and the legacy tray/pet/quick-prompt locale groups were removed from dsh-glance.

## [2.0.1] - 2026-12-29

### Removed

- Removed the bundled `dsh-glance-dsbot-plugin` (DS Bot adapter) together with its onboarding/refresh logic, i18n strings, packaging and release version sync; the plugin now lives in `bot-glance` as `bot-glance-dsh-plugin`.

## [2.0.0] - 2026-12-28

### Added

- Split the DSH WebKit6 frontend out of bot-glance into the standalone `dsh-glance` package (version reset to 2.x to distinguish the new standalone frontend from the legacy 1.x dsh-glance line).
- Register `x-scheme-handler/dsh` and accept upstream `dsh://open` plus the plugin-extended `dsh://session/<id>` deep link.
- Move the DSH appearance plugin, DS-Bot adapter plugin, theme and main-window preferences to `dsh-glance`'s own `~/.config/dsh-glance` namespace.
- Add the `dsh://` session opener to the appearance plugin (`window.__dshGlanceOpenUrl` and `dsh://session/<id>` link interception).

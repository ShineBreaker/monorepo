# Changelog

All notable changes to dsh-glance are documented in this file.

## [Unreleased]

## [2.0.1] - 2026-12-29

### Removed

- Removed the bundled `dsh-glance-dsbot-plugin` (DS Bot adapter) together with its onboarding/refresh logic, i18n strings, packaging and release version sync; the plugin now lives in `bot-glance` as `bot-glance-dsh-plugin`.

## [2.0.0] - 2026-12-28

### Added

- Split the DSH WebKit6 frontend out of bot-glance into the standalone `dsh-glance` package (version reset to 2.x to distinguish the new standalone frontend from the legacy 1.x dsh-glance line).
- Register `x-scheme-handler/dsh` and accept upstream `dsh://open` plus the plugin-extended `dsh://session/<id>` deep link.
- Move the DSH appearance plugin, DS-Bot adapter plugin, theme and main-window preferences to `dsh-glance`'s own `~/.config/dsh-glance` namespace.
- Add the `dsh://` session opener to the appearance plugin (`window.__dshGlanceOpenUrl` and `dsh://session/<id>` link interception).

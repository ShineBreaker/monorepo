# Changelog

All notable changes to dsh-glance are documented in this file.

## [0.1.0] - 2026-12-27

### Added

- Split the DSH WebKit6 frontend out of bot-glance into the standalone `dsh-glance` package.
- Register `x-scheme-handler/dsh` and accept upstream `dsh://open` plus the plugin-extended `dsh://session/<id>` deep link.
- Move the DSH appearance plugin, DS-Bot adapter plugin, theme and main-window preferences to `dsh-glance`'s own `~/.config/dsh-glance` namespace.

# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Versioning and release rules are documented in [docs/RELEASE.md](../../../docs/dsh-glance/RELEASE.md).

## [Unreleased]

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

[Unreleased]: https://github.com/ShineBreaker/monorepo/compare/dsh-glance-v1.0.1...HEAD
[1.0.1]: https://github.com/ShineBreaker/monorepo/compare/dsh-glance-v1.0.0...dsh-glance-v1.0.1
[1.0.0]: https://github.com/ShineBreaker/monorepo/releases/tag/dsh-glance-v1.0.0

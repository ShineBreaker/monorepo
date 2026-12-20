# Changelog

All notable changes to this project are documented in this file. The format
follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project
uses [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.4.0] - 2026-12-13

The localized cockpit release: every cockpit surface now ships in English,
Simplified Chinese, and Japanese, and the repo auto-loads its own extension.

### Added

- MAGI can be reopened with `Alt+E` and its unit/control rows accept left-click while
  preserving keyboard parity.
- Focused MAGI overlays report a blocked question status to terminal supervisors.
- Failed agent settlements now receive a distinct, reassuring cockpit debrief instead of
  the success/victory treatment.
- Added `docs/PI-API.md`, a public-interface and event-boundary playbook for collaborators.
- Added complete English, Simplified Chinese, and Japanese cockpit copy with system-locale
  detection, `piUi.language`, `/eva lang`, MAGI `l` cycling, and CJK-aware width coverage.
- Added `piUi.ambientIntervalMs` to tune rich-mode idle animation cadence (default 60ms).
- Added a project-local `.pi/settings.json`, so running `pi` inside this repository
  loads the extension once project trust is granted.

### Changed

- Expanded `AGENTS.md` with product, accessibility, lifecycle, performance, and collaboration
  contracts that make the visual ambition measurable.
- Localized the editor, telemetry, launch briefing, MAGI overlay, comms, notifications, and
  debriefs while preserving Pi-provided model, tool, path, and authorization text.
- Rich-mode idle ambient animation now runs at 60ms by default (previously 250ms),
  configurable through `piUi.ambientIntervalMs` (16–1000ms).

## [0.3.0] - 2026-12-13

The living cockpit release. The v2 widgets are gone; rendering is now driven by
precomputed motion primitives, a multi-tier timer engine, and async data
sources, and the visual spec lives in [DESIGN.md](../../../docs/pi-ui/DESIGN.md).

### Added

- `widgets/mecha-hud.ts` — below-editor telemetry (CORE, MAGI triad LEDs, LCL
  thermal gauge, 14-column Braille oscilloscope, 180ms decode COMMS) paired with
  a 10×4 two-tone animated ASCII mecha visor in seven moods, in `full`,
  `compact`, and `minimal` layouts.
- `widgets/launch-header.ts` — NERV startup briefing with emblem sheen, dual-row
  oscilloscope, sequential MAGI ignition, module list, knowledge-base probe, and
  sortie log; collapses on `agent_start`.
- `widgets/magi-overlay.ts` — interactive `/eva` diagnostic overlay with live
  visor, triad bars, sortie statistics, and hotkeys (`1`–`4`, `c`, `m`, `h`).
- `widgets/cockpit-editor.ts` — angular command frame with ambient breathing
  borders, traveling phosphor comets, ignition shockwave, Pattern Red hazard
  chevrons, live callsign/path/git status, Sync Ratio, and Drive readout.
- `shared/motion.ts` — zero-allocation `SIN_LUT`, Braille wave and dual-row
  oscilloscope renderers, living rail animation, and tween stepping.
- `shared/theme.ts` — 8 precomputed `EvaPalette` phosphor/thermal/ANSI ramps, so
  render loops never run `hslToRgb` or `Math.sin`.
- `shared/scheduler.ts` — demand-driven timer tiers (`rich` 60ms burst / 250ms
  ambient, `eco` 100ms active with no idle timers, `off` minute clock only).
- `shared/telemetry.ts` — smooth-tweened Neural Sync Ratio, `400.0% BERSERK`
  overdrive, contextual bridge comms, and sortie debrief notifications.
- `data/git-poller.ts`, `data/plugin-bridge.ts`, `data/settings.ts` — async
  porcelain-v2 git polling, agenote/discovery bridge, and settings reader.
- Bundled `nerv-eva` theme (`themes/nerv-eva.json`).
- `tests/perf.bench.ts` and `bun run bench` performance budgets.

### Changed

- Extension entry (`index.ts`) rewired for pi 1.9+ contracts: immutable
  `render()` results, mandatory width invariant, TUI-guarded registration, and
  full disposal of timers, pollers, and process listeners on shutdown.
- HUD motion now follows `/eva rich | eco | off` tiers plus auto-detection for
  SSH, CI, and non-TTY sessions; `PI_UI_ANIMATIONS` overrides it.
- `/eva` overlay hotkeys expand to unit presets (`1`–`4`), layout cycle, motion
  tier cycle, and header toggle.
- Reverted the layout-padding experiment (`61357c9`); the extension follows pi's
  native static layout again.

### Removed

- v2 modules `widgets/pet.ts`, `widgets/status-bar.ts`,
  `widgets/welcome-box.ts`, and `widgets/editor.ts`.

### Fixed

- Model switches now refresh context window, context usage, and the clamped
  thinking level instead of leaving stale cockpit telemetry.
- Nerd Font detection falls back to `TERM` when `TERM_PROGRAM` is stripped by
  terminal multiplexers.

## [0.2.0] - 2026-11-28

### Added

- v2 full-screen cockpit layout: round-bordered custom editor with status
  colors, placeholder and integrated status bar, plus vertically centered
  welcome box and pilot pet with blink celebration and refined context bar.

### Changed

- Git status polling and the agenote health probe moved to background workers,
  and the animation loop consolidated into a single shared tick.

## [0.1.1] - 2026-11-20

### Added

- Unified icon module and provider name display.

### Fixed

- Auto-hide behavior for the header widget and assorted rendering bugs.

## [0.1.0] - 2026-11-18

### Added

- Initial release: NERV-styled welcome box, pilot pet, and powerline status bar.

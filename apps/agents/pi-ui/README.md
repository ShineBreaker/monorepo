# pi-ui

EVA-inspired **Living Tactical Cockpit** TUI extension for [`pi`](https://github.com/earendil-works/pi) (`@earendil-works/pi-coding-agent` 1.9+).

Turns your coding agent session into a responsive, breathing NERV / MAGI command cockpit with sub-pixel Braille oscilloscopes, traveling phosphor borders, a two-tone multi-frame animated mecha visor, live MAGI triad voting LEDs, and sub-millisecond rendering latency.

## Install

```sh
# from GitHub (tracks main; `pi update --extensions` pulls new commits)
pi install git:github.com/ShineBreaker/pi-ui

# or load a local clone without copying it
pi install /path/to/pi-ui
```

Then optionally set `"theme": "nerv-eva"` in `settings.json` to use the bundled theme.

This repository also commits a project-local `.pi/settings.json`, so starting
`pi` inside the clone loads the extension from the repository root (`".."` in
its package list) once you grant project trust. No global install is needed for
the local workflow; `.pi/git/` is only a local cache and stays git-ignored.

## Features

- **Living Phosphor Cockpit Editor (`widgets/cockpit-editor.ts`)** — Angular `┏━┓` / `┗━┛` command frame with ambient breathing borders (`breath`), traveling phosphor comets (`energy`), 360ms ignition shockwaves on submit (`shockwave`), Pattern Red scrolling hazard chevrons (`hazard`), live unit callsign, path, git porcelain-v2 status, active weapon/tool badge, smooth-tweened Sync Ratio, and Drive (thinking level).
- **Mecha Telemetry HUD (`widgets/mecha-hud.ts`)** — Below-editor cockpit telemetry (`CORE` + live `M▪ B▪ C▪` MAGI Triad LEDs, thermal-gradient `LCL` saturation gauge, `SYNC` + 14-col Braille oscilloscope, snappy 180ms decode `COMMS`) paired with a 10×4 pure-ASCII two-tone animated mecha visor (`standby`, `locked`, `engaging`, `victory`, `caution`, `critical`, `awaiting`). Supports `full`, `compact`, and `minimal` layouts.
- **Launch Briefing (`widgets/launch-header.ts`)** — Instant `t=0` dual-column NERV startup briefing with diagonal phosphor emblem sheen, dual-row twin-wave harmonic oscilloscope, MAGI sequential ignition, `SYS.MODULES`, async `MAGI.KB`, `SORTIE.LOG`, and tactical tips. Collapses automatically on `agent_start`.
- **MAGI Diagnostic Overlay (`/eva`)** — Interactive `/eva` overlay featuring live dual-wave oscilloscope, live animated two-tone visor, MELCHIOR / BALTHASAR / CASPER triad bars, sortie statistics, and live hotkeys (`1-4` unit presets, `c` layout cycle, `m` motion fidelity cycle, `h` header toggle, `l` language cycle).
- **Localized cockpit copy (`shared/i18n.ts`)** — Full English, Simplified Chinese, and Japanese UI copy for the editor, HUD, launch briefing, MAGI overlay, telemetry, and debriefs. Model, provider, tool, file, and permission-prompt text remains exactly as Pi supplies it.
- **Emotional Pilot Engine (`shared/telemetry.ts`)** — Smooth-tweened Neural Sync Ratio (`42.0%` → `99.9%`, plus `400.0% BERSERK` overdrive on `max` thinking + high sync/streak), contextual Bridge Comms, late-night watch awareness, and sortie debrief notifications.
- **Bundled `nerv-eva` Theme (`themes/nerv-eva.json`)** — Optional dark NERV Amber / Eva-01 Violet theme exported via `package.json`.

## Commands

- `/eva` — Open the interactive MAGI diagnostic & customization overlay
- `Alt+E` — Reopen the MAGI overlay from anywhere in the interactive TUI
- `/eva nerv | 01 | 02 | 00` — Switch unit colorway (`NERV-HQ`, `UNIT-01`, `UNIT-02`, `UNIT-00`)
- `/eva full | compact | minimal` — Switch below-editor HUD layout
- `/eva rich | eco | off` — Switch motion fidelity tier (`rich`: 16.6 FPS burst and ambient by default; `eco`: 10 FPS active / 0 idle intervals; `off`: static)
- `/eva header` — Toggle the launch briefing header
- `/eva lang en|zh|ja|auto` — Switch cockpit language (`auto` follows system locale; defaults to English if unsupported)
- MAGI `l` — Cycle English → 简体中文 → 日本語
- `/eva reset` — Restore defaults

Inside MAGI, the unit badges and control row also accept left-click. Keyboard and mouse
controls intentionally operate on the same state transitions, so a terminal without mouse
tracking retains the complete experience.

## Configuration

Optional settings in `settings.json` (`~/.pi/agent/settings.json` or `$XDG_CONFIG_HOME/pi/settings.json`):

```json
{
  "theme": "nerv-eva",
  "piUi": {
    "unit": "nerv",
    "layout": "full",
    "motion": "rich",
    "ambientIntervalMs": 60,
    "language": "auto",
    "celebrationThresholdMs": 15000
  }
}
```

`piUi.language` accepts `en`, `zh`, `ja`, or `auto` (default). Auto detection follows
`LC_ALL`, `LC_MESSAGES`, `LANG`, then `LANGUAGE`, and falls back to English. `/eva lang`
changes only the active session; put a preference in `settings.json` to make it the startup
default. Switching language updates live widget copy, comms, the thinking label, and the
launch briefing without changing the selected tips or the pilot's prompt. All localized
rendering is measured with Pi's terminal-column `visibleWidth`, including CJK wide glyphs.

`piUi.ambientIntervalMs` controls the idle animation cadence in `rich` mode. It defaults
to `60` ms (~16.6 FPS); supported values are 16–1000 ms. Invalid values use the default.
`eco` and `off` modes are unaffected.

Environment overrides:
- `PI_UI_ANIMATIONS=0|1` — Force animations off/on (auto-disabled over SSH, CI, or non-TTY)
- `POWERLINE_NERD_FONTS=0|1` — Force Nerd Font icons off/on

## Performance Architecture

- **Zero synchronous I/O on startup/render**: All git, filesystem discovery, session listing, and agenote health checks run asynchronously off the main thread.
- **Bounded multi-tier scheduler (`shared/scheduler.ts`)**: `rich` (60ms burst / configurable ambient, 60ms by default), `eco` (100ms active / 0 idle intervals), `off` (minute clock only).
- **Precomputed motion/color LUTs (`shared/motion.ts`, `shared/theme.ts`)**: 256-entry `SIN_LUT` + 8 precompiled `EvaPalette` phosphor/thermal ramps avoid per-frame trigonometry and palette construction; cached frames reuse immutable line arrays.
- **Memoized immutable rendering**: `O(1)` border width calculation and `(version, width)` render caches in all components, strictly preserving `render()` immutability.

## Verification

```bash
bun install
bun run typecheck
bun test
bun run bench
```

See [DESIGN.md](../../../docs/pi-ui/DESIGN.md) for the full visual and telemetry specification, and [AGENTS.md](AGENTS.md) for contributor invariants.
Tag pushes (`pi-ui-v*`) are routed by the monorepo's [central Release workflow](../../../.github/workflows/release.yml), which reruns the project gate and publishes the matching CHANGELOG section as a GitHub Release.
The Pi integration map for future extension work lives in [docs/PI-API.md](../../../docs/pi-ui/PI-API.md).

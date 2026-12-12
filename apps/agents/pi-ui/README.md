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

## Features

- **Living Phosphor Cockpit Editor (`widgets/cockpit-editor.ts`)** — Angular `┏━┓` / `┗━┛` command frame with ambient breathing borders (`breath`), traveling phosphor comets (`energy`), 360ms ignition shockwaves on submit (`shockwave`), Pattern Red scrolling hazard chevrons (`hazard`), live unit callsign, path, git porcelain-v2 status, active weapon/tool badge, smooth-tweened Sync Ratio, and Drive (thinking level).
- **Mecha Telemetry HUD (`widgets/mecha-hud.ts`)** — Below-editor cockpit telemetry (`CORE` + live `M▪ B▪ C▪` MAGI Triad LEDs, thermal-gradient `LCL` saturation gauge, `SYNC` + 14-col Braille oscilloscope, snappy 180ms decode `COMMS`) paired with a 10×4 pure-ASCII two-tone animated mecha visor (`standby`, `locked`, `engaging`, `victory`, `caution`, `critical`, `awaiting`). Supports `full`, `compact`, and `minimal` layouts.
- **Launch Briefing (`widgets/launch-header.ts`)** — Instant `t=0` dual-column NERV startup briefing with diagonal phosphor emblem sheen, dual-row twin-wave harmonic oscilloscope, MAGI sequential ignition, `SYS.MODULES`, async `MAGI.KB`, `SORTIE.LOG`, and tactical tips. Collapses automatically on `agent_start`.
- **MAGI Diagnostic Overlay (`/eva`)** — Interactive `/eva` overlay featuring live dual-wave oscilloscope, live animated two-tone visor, MELCHIOR / BALTHASAR / CASPER triad bars, sortie statistics, and live hotkeys (`1-4` unit presets, `c` layout cycle, `m` motion fidelity cycle, `h` header toggle).
- **Emotional Pilot Engine (`shared/telemetry.ts`)** — Smooth-tweened Neural Sync Ratio (`42.0%` → `99.9%`, plus `400.0% BERSERK` overdrive on `max` thinking + high sync/streak), contextual Bridge Comms, late-night watch awareness, and sortie debrief notifications.
- **Bundled `nerv-eva` Theme (`themes/nerv-eva.json`)** — Optional dark NERV Amber / Eva-01 Violet theme exported via `package.json`.

## Commands

- `/eva` — Open the interactive MAGI diagnostic & customization overlay
- `/eva nerv | 01 | 02 | 00` — Switch unit colorway (`NERV-HQ`, `UNIT-01`, `UNIT-02`, `UNIT-00`)
- `/eva full | compact | minimal` — Switch below-editor HUD layout
- `/eva rich | eco | off` — Switch motion fidelity tier (`rich`: 16.6 FPS burst / 4 FPS ambient; `eco`: 10 FPS active / 0 idle intervals; `off`: static)
- `/eva header` — Toggle the launch briefing header
- `/eva reset` — Restore defaults

## Configuration

Optional settings in `settings.json` (`~/.pi/agent/settings.json` or `$XDG_CONFIG_HOME/pi/settings.json`):

```json
{
  "theme": "nerv-eva",
  "piUi": {
    "unit": "nerv",
    "layout": "full",
    "motion": "rich",
    "celebrationThresholdMs": 15000
  }
}
```

Environment overrides:
- `PI_UI_ANIMATIONS=0|1` — Force animations off/on (auto-disabled over SSH, CI, or non-TTY)
- `POWERLINE_NERD_FONTS=0|1` — Force Nerd Font icons off/on

## Performance Architecture

- **Zero synchronous I/O on startup/render**: All git, filesystem discovery, session listing, and agenote health checks run asynchronously off the main thread.
- **Bounded multi-tier scheduler (`shared/scheduler.ts`)**: `rich` (60ms burst / 250ms ambient), `eco` (100ms active / 0 idle intervals), `off` (minute clock only).
- **Zero-allocation motion LUTs (`shared/motion.ts`, `shared/theme.ts`)**: 256-entry `SIN_LUT` + 8 precompiled `EvaPalette` phosphor/thermal ramps + ANSI run-length grouping.
- **Memoized immutable rendering**: `O(1)` border width calculation and `(version, width)` render caches in all components, strictly preserving `render()` immutability.

## Verification

```bash
bun install
bun run typecheck
bun test
bun run bench
```

See [DESIGN.md](DESIGN.md) for the full visual and telemetry specification, and [AGENTS.md](AGENTS.md) for contributor invariants.

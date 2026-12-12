# pi-ui

EVA-inspired tactical cockpit TUI extension for [`pi`](https://github.com/earendil-works/pi) (`@earendil-works/pi-coding-agent` 1.9+).

Turns your coding agent session into a responsive NERV / MAGI command cockpit with live Sync Ratio telemetry, Bridge Comms, 4 unit colorways, and sub-millisecond rendering latency.

## Features

- **Cockpit Editor (`widgets/cockpit-editor.ts`)** — Angular `┏━┓` / `┗━┛` command frame with live unit callsign, path, git porcelain-v2 status, active weapon/tool badge, Sync Ratio, Drive (thinking level), and submit impulse flash.
- **Mecha Telemetry HUD (`widgets/mecha-hud.ts`)** — Below-editor cockpit telemetry (`CORE`, `LCL`, `SYNC`, `COMMS`) paired with a 10×4 pure-ASCII mecha visor (`standby`, `blink`, `locked`, `engaging`, `victory`, `caution`, `critical`, `awaiting`). Supports `full`, `compact`, and `minimal` layouts.
- **Launch Briefing (`widgets/launch-header.ts`)** — Instant `t=0` dual-column NERV startup briefing (`SYS.MODULES`, async `MAGI.KB` agenote metrics, `SORTIE.LOG` recent sessions, tactical tips), collapsed automatically on `agent_start`.
- **MAGI Diagnostic Overlay (`/eva`)** — Interactive `/eva` overlay with MAGI triad readout, sortie statistics, and live hotkeys (`1-4` presets, `c` layout cycle, `a` animations, `h` header toggle).
- **Emotional Pilot Engine (`shared/telemetry.ts`)** — Reactive Neural Sync Ratio (`42.0%` → `99.9%`, plus `400.0% BERSERK` overdrive on `max` thinking + high sync/streak), contextual Bridge Comms, late-night watch awareness, and sortie debrief notifications.
- **Bundled `nerv-eva` Theme (`themes/nerv-eva.json`)** — Optional dark NERV Amber / Eva-01 Violet theme exported via `package.json`.

## Commands

- `/eva` — Open the interactive MAGI diagnostic & customization overlay
- `/eva nerv | 01 | 02 | 00` — Switch unit colorway (`NERV-HQ`, `UNIT-01`, `UNIT-02`, `UNIT-00`)
- `/eva full | compact | minimal` — Switch below-editor HUD layout
- `/eva anim [on|off]` — Toggle cockpit animations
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
    "animations": true,
    "celebrationThresholdMs": 15000
  }
}
```

Environment overrides:
- `PI_UI_ANIMATIONS=0|1` — Force animations off/on (auto-disabled over SSH, CI, or non-TTY)
- `POWERLINE_NERD_FONTS=0|1` — Force Nerd Font icons off/on

## Performance Architecture

- **Zero synchronous I/O on startup/render**: All git, filesystem discovery, session listing, and agenote health checks run asynchronously off the main thread.
- **Demand-driven scheduler (`shared/scheduler.ts`)**: Zero periodic intervals while idle (only one-shot minute-boundary clock and rare blink timers); single 125ms tick only during active sorties.
- **Precomputed 24-bit ANSI LUT (`shared/theme.ts`)**: All 8 preset/appearance palettes compiled once at load.
- **Memoized immutable rendering**: `O(1)` border width calculation and `(version, width)` render caches in all components, strictly preserving `render()` immutability.

## Verification

```bash
bun install
bun run typecheck
bun test
bun run bench
```

See [DESIGN.md](DESIGN.md) for the full visual and telemetry specification, and [AGENTS.md](AGENTS.md) for contributor invariants.

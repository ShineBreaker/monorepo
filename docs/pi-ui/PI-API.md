# Pi API Playbook

This file is the short operational map for agents changing `pi-ui`. It records why each
Pi 1.9+ interface is used, what state it is allowed to mutate, and how to test it without
launching a real model.

## Registration Boundary

`index.ts` installs the cockpit only from `session_start` after checking both
`ctx.mode === "tui"` and `ctx.hasUI`. This keeps print, JSON, and RPC sessions free of
terminal widgets. The extension still registers `/eva` at load time because command
registration is harmless; the command itself repeats the TUI guard before opening UI.

The installed declarations under `node_modules/@earendil-works/pi-coding-agent/dist/` are
the API authority. Internal interactive-mode helpers are implementation details and may
change without a type-level contract.

## UI Surface Map

| Pi interface | Cockpit use | Cleanup / safety |
| --- | --- | --- |
| `ctx.ui.setHeader` | Startup briefing, cleared on `agent_start` | Replace with an empty component when hidden |
| `ctx.ui.setEditorComponent` | Angular `CockpitEditor` | `CustomEditor` delegates normal editor behavior to Pi |
| `ctx.ui.setWidget` | Below-editor `MechaHud` | Component caches are invalidated by Pi |
| `ctx.ui.setFooter` | Empty footer plus branch subscription | Return `dispose()` and stop the poller on shutdown |
| `ctx.ui.custom` | Focused MAGI overlay | `overlay: true`, blocked question status, `done()` on close |
| `pi.registerShortcut` | Conflict-aware `Alt+E` global reopen gesture | Pi resolves keybinding conflicts and routes it through the editor |
| `pi.registerCommand` | `/eva` control surface, including `/eva lang` | Keep command parsing in the TUI guard; translate descriptions and replies |
| `ctx.ui.setTitle` | Project and sortie title | Skip when `ORCA_PANE_KEY` owns the titlebar |
| `ctx.ui.setHiddenThinkingLabel` | Replace collapsed reasoning label | Set on session start and update after locale changes |
| `ctx.ui.setWorkingVisible` | Remove duplicate Pi working row | Cockpit editor owns the active rail |
| `ctx.ui.notify` | Debrief and Pattern Red alerts | Never notify on every streamed token |

`setStatus`, `setWorkingMessage`, editor text helpers, and tool expansion controls remain
available for future surfaces. Add one only when the visual contract has a clear place for
its output; an API call without a user-facing purpose is not ambition, it is noise.

## Event Semantics

| Event | Reducer / effect | Render policy |
| --- | --- | --- |
| `session_start` | Build state, start async probes, install UI | One initial render; async probes render when settled |
| `input` | Lock directive, flash and shockwave | Immediate render, never token-driven |
| `agent_start` | Enter engaging mood, hide briefing | Immediate render and active scheduler |
| `turn_start` | Increment turns and sync | Immediate render |
| `tool_execution_start` | Add active weapon, pulse waveform | Immediate render |
| `tool_execution_end` | Resolve weapon, streak/error, refresh context | Immediate render and bounded git refresh |
| `ui_prompt_start/end` | Enter and restore awaiting state | Immediate render |
| `agent_before_settle` | Record `event.outcome === "error"` | No render by itself |
| `agent_settled` | Final debrief, stop active loops, notify | Immediate render; victory only for success |
| `model_select` | Refresh model, thinking, and context window | Immediate render |
| `session_compact/tree` | Refresh context and comms | Immediate render |
| `session_shutdown` | Dispose everything | No UI work after disposal |

Pi can retry, compact, or continue after `agent_end`; use `agent_settled` for the final
sortie and `agent_before_settle` for its outcome. `message_update` is intentionally absent:
streaming tokens must not turn the renderer into a per-token scheduler.

## Overlay Contract

`/eva` and `Alt+E` call the same `openCockpitOverlay` path. Register the shortcut with
`pi.registerShortcut` rather than intercepting raw terminal input: Pi can detect conflicts
with built-in actions and route the gesture through the custom editor safely. The overlay supports:

- keys `1`–`4` for unit presets;
- `c` for layout, `m`/`a` for motion, `h` for briefing;
- `Esc`, `q`, or `Enter` to close;
- left-click targets for the same unit and control rows;
- width-aware rendering with a `visibleWidth(line) <= width` guard.

The overlay reports a blocked question status while focused. This is host integration, not
decoration: terminal supervisors can distinguish a pilot waiting for the cockpit from an
idle or failed process.

## Locale Boundary

`piUi.language` is read from the normal settings object during TUI session startup. `auto`
uses `LC_ALL`, `LC_MESSAGES`, `LANG`, then `LANGUAGE`, with English as the safe fallback.
The session locale belongs to `CockpitState`, not process-global mutation. `/eva lang`
changes that state without writing the user's settings file; `l` and the MAGI language click
target use the same reducer. Update the existing hidden-thinking label and request one
render, but do not restart Pi, the scheduler, extension discovery, or agent execution.

`shared/i18n.ts` owns cockpit labels and emotional copy. Preserve model/provider/tool names,
paths, and Pi-provided authorization titles. Locale-aware widgets must use Pi's terminal
width utilities; tests cover English, Simplified Chinese, and Japanese at compact and wide
terminal sizes. Add every new catalog key in all three languages before adding its renderer.

## Motion Configuration

`piUi.ambientIntervalMs` configures the idle animation interval in `rich` motion mode. The
default is `60` ms; values from `16` through `1000` ms are accepted, and invalid values fall
back to the default. This is read once at TUI session startup. Active/burst animation remains
at `60` ms; `eco` and `off` behavior is unchanged.

## Test Harness Rules

The tests mock only the public surface used by the extension: `registerCommand`,
`registerShortcut`, `setHeader`, `setFooter`, `setWidget`, `setEditorComponent`, `custom`,
`onTerminalInput`, `notify`, and title helpers. Keep the performance benchmark's extension
registration stub in sync with newly required host methods. When adding a UI call, add it to
the harness and test its shutdown behavior. For render
tests, strip ANSI only for semantic assertions, and use `visibleWidth` for every width
assertion. For event tests, inject timestamps so emotional transitions are deterministic.

Before declaring a change complete, run the three commands in `AGENTS.md`; benchmark output
is part of the contract, not an optional profiling anecdote.

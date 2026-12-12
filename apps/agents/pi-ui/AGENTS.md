# AGENTS.md — `pi-ui` Engineering Contract

Read [DESIGN.md](DESIGN.md) before changing visual layout, unit palettes, HUD modes, visor art, or pilot telemetry rules.

## Architecture

- `index.ts` — Extension entry: lifecycle wiring, `/eva` command, resource cleanup on `session_shutdown`.
- `shared/` — Pure state, precomputed palettes & color ramps (`theme.ts`), zero-alloc motion primitives & Braille oscilloscope (`motion.ts`), multi-tier timer engine (`scheduler.ts`), telemetry state machine (`telemetry.ts`), O(1) formatting (`format.ts`), icons (`icons.ts`), and types (`types.ts`).
- `data/` — Async git porcelain-v2 poller (`git-poller.ts`), async discovery/agenote bridge (`plugin-bridge.ts`), settings reader (`settings.ts`).
- `widgets/` — `launch-header.ts`, `cockpit-editor.ts`, `mecha-hud.ts`, `magi-overlay.ts`, `empty-footer.ts`.
- `themes/` — `nerv-eva.json` conforming strictly to pi's theme schema.

## Pi 1.9+ Extension Contracts

- **Render immutability**: Treat every array returned by `render()` and `super.render(width)` as read-only (`readonly string[]`). Copy with `.slice()` before modifying lines, and return the cached array reference when inputs are unchanged.
- **Line width invariant**: Every rendered line must satisfy `visibleWidth(line) <= width`. Clear render caches inside `invalidate()` so theme or resize changes take effect immediately.
- **TUI guard**: Guard all UI registration behind `ctx.mode === "tui" && ctx.hasUI` inside `session_start`.
- **Package manifest**: Keep `@earendil-works/pi-coding-agent` and `@earendil-works/pi-tui` in `peerDependencies` as `"*"` and in `devDependencies` for typechecking/testing. Never place host-provided pi packages in `dependencies`.
- **Title ownership**: Skip `ctx.ui.setTitle()` when `process.env.ORCA_PANE_KEY` is present so Orca's titlebar extension retains sole control.
- **Shutdown hygiene**: Dispose scheduler timers, git poller, subscriptions, and remove any `process.on("exit", ...)` listener inside `session_shutdown` (also guard async callbacks with a `disposed` flag).
- **Visor width safety**: Keep fixed-column ASCII visor art strictly 1-column printable ASCII (no ambiguous-width Unicode symbols or emoji).
- **Theme schema**: Keep `themes/nerv-eva.json` restricted to the exact top-level and `colors`/`vars`/`export` keys accepted by pi's built-in themes.

## Performance Invariants

- Run zero synchronous subprocesses (`execSync`) or recursive directory walks inside `session_start`, event hooks, or `render()`.
- Bound `UiScheduler` cadence by `MotionMode`: `rich` uses 60ms active/burst and 250ms ambient breath; `eco` uses 100ms active and zero idle intervals; `off` uses zero animation timers (minute clock only).
- Never call `tui.requestRender()` from `message_update` streaming token events.
- Use precomputed ANSI palettes/ramps from `shared/theme.ts`, `SIN_LUT` from `shared/motion.ts` (zero `hslToRgb`/`Math.sin` in render loops), and O(1) width calculation in `fitAngularBorder` / `renderLivingBorder`.

## Verification & Commits

Run before every commit:

```bash
bun run typecheck
bun test
bun run bench
```

Commit each completed, verified step atomically with conventional commit messages (`feat(...)`, `refactor(...)`, `fix(...)`, `docs(...)`, `chore(...)`).

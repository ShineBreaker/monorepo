# AGENTS.md — `pi-ui` Engineering Contract

Read [DESIGN.md](DESIGN.md) before changing visual layout, unit palettes, HUD modes, visor art, or pilot telemetry rules.

## Architecture

- `index.ts` — Extension entry: lifecycle wiring, `/eva` command, resource cleanup on `session_shutdown`.
- `shared/` — Pure state, precomputed palettes (`theme.ts`), demand-driven timer engine (`scheduler.ts`), telemetry state machine (`telemetry.ts`), O(1) formatting (`format.ts`), icons (`icons.ts`), and types (`types.ts`).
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
- Keep `UiScheduler` idle when the agent is idle (use one-shot minute-boundary clock and blink timers; run the periodic tick only while `workState === "engaging"`).
- Never call `tui.requestRender()` from `message_update` streaming token events.
- Use precomputed ANSI palettes from `shared/theme.ts` and O(1) width calculation in `fitAngularBorder`; avoid iterative per-column truncation loops.

## Verification & Commits

Run before every commit:

```bash
bun run typecheck
bun test
bun run bench
```

Commit each completed, verified step atomically with conventional commit messages (`feat(...)`, `refactor(...)`, `fix(...)`, `docs(...)`, `chore(...)`).

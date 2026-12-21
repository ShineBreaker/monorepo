# AGENTS.md — `pi-ui` Engineering Contract

`pi-ui` is a living terminal cockpit, not a collection of decorative widgets. Preserve
the two equal goals: the pilot should feel accompanied by a precise, responsive machine,
and the machine must never steal attention through jank, layout drift, or noisy motion.

All UI/UX work follows the repository [global design guidelines](../../../docs/DESIGN.md); they take precedence over this project's design rules.

## First Pass

1. Read [docs/pi-ui/DESIGN.md](../../../docs/pi-ui/DESIGN.md) before changing layout, palette, HUD mode, visor art,
   emotional copy, or telemetry rules.
2. Read [docs/pi-ui/PI-API.md](../../../docs/pi-ui/PI-API.md) before adding an event, UI method, shortcut,
   overlay, mouse handler, or lifecycle resource.
3. Search the existing tests and the installed `node_modules/@earendil-works/` type
   declarations before assuming an API shape. Pi's internal method names are not an
   extension contract.
4. Make the smallest coherent change, then update the design and operator documentation
   when the observable cockpit behavior changes.

Completion means the implementation, tests, docs, and performance measurements agree;
an attractive frame that violates one of those is unfinished.

## Source Map

- `index.ts` — Extension entry, lifecycle wiring, `/eva` and `Alt+E`, UI registration,
  asynchronous callback guards, and shutdown ownership.
- `shared/types.ts` — State vocabulary and stable domain boundaries.
- `shared/telemetry.ts` — Pure pilot state machine, Sync Ratio, Drive, mood, comms, and
  debrief semantics. Keep emotional behavior deterministic and testable with injected time.
- `shared/theme.ts` — Precomputed dark/light palettes and ramps. This is the only source
  for unit colors and motion colors.
- `shared/motion.ts` — Pure render primitives, LUTs, Braille waveforms, rails, gauges,
  visor-adjacent animation helpers, and tween steps.
- `shared/scheduler.ts` — The only owner of periodic and one-shot animation timers.
- `shared/format.ts` — Width-safe, O(1) formatting helpers.
- `shared/i18n.ts` — Typed English/Simplified Chinese/Japanese copy catalog, system-locale
  resolution, semantic labels, and locale-aware duration formatting.
- `data/` — Async boundaries only: git porcelain-v2 polling, bounded discovery, settings,
  and the optional agenote bridge.
- `widgets/` — Presentation surfaces: launch briefing, cockpit editor, telemetry HUD,
  MAGI overlay, and footer subscription.
- `themes/` — Pi theme-schema assets only; do not place extension runtime configuration here.
- `tests/` — Contract tests, state-machine tests, width tests, integration harnesses, and
  the microbenchmark budget in `tests/perf.bench.ts`.

## Product Contract

- **Presence**: Idle UI breathes quietly; active work becomes vivid; completion celebrates
  without blocking the next directive; failure is clear and reassuring rather than punitive.
- **Meaning**: Every persistent glyph communicates state. Decorative motion must stop or
  become calm when it has no telemetry to carry.
- **Trust**: Never show a victory state for an error. Never report a context percentage
  without its window when the window is known. Never hide a critical context state behind
  a compact label that cannot be understood.
- **Agency**: `/eva` and `Alt+E` open the same MAGI control surface. Keyboard controls and
  left-click controls must stay equivalent. `Esc`, `q`, and `Enter` close the overlay.
- **Accessibility**: A semantic color must have a textual state label. Light appearance
  must remain readable. Fixed-column visor art uses printable ASCII only; Nerd Font icons
  always have an ASCII fallback.
- **Responsive hierarchy**: At narrow widths, remove optional ornament before telemetry;
  remove telemetry before the editor. Every surface must degrade to a legible, width-safe
  result instead of wrapping an angular rail.
- **Language parity**: Every cockpit-owned user-facing string belongs in `shared/i18n.ts`.
  Keep all keys present in `en`, `zh`, and `ja`; preserve Pi-provided model, provider, tool,
  file, and permission-prompt text verbatim. `/eva lang en|zh|ja|auto` changes the session;
  MAGI `l` cycles English → Chinese → Japanese. `piUi.language` sets the startup preference.
- **CJK geometry**: Use Pi `visibleWidth`/`fitExactWidth`/`truncateToWidth` for rendered
  text and click targets. Never use JavaScript `.length` to measure translated labels;
  width tests must cover all three locales at narrow, breakpoint, and wide sizes.

## Pi 1.9+ Contracts

- **TUI guard**: Guard all UI registration behind `ctx.mode === "tui" && ctx.hasUI`
  inside `session_start`. Non-TUI modes must keep the extension importable and silent.
- **Public APIs only**: Verify methods in the installed declaration files. Use `setHeader`,
  `setFooter`, `setWidget`, `setEditorComponent`, `custom`, `onTerminalInput`, and the
  documented event names; never call similarly named internal `setExtension*` methods.
- **Render immutability**: Treat every array returned by `render()` and `super.render(width)`
  as read-only (`readonly string[]`). Copy with `.slice()` before modifying lines, and
  return the cached array reference when inputs are unchanged.
- **Line width invariant**: Every rendered line must satisfy `visibleWidth(line) <= width`.
  Use `truncateToWidth` for styled text, exact padding only where a frame requires it, and
  clear render caches inside `invalidate()` so theme and resize changes apply immediately.
- **Locale cache keys**: A locale transition increments cockpit state version and rerenders
  existing surfaces. Include locale-derived state in every cache key through `version`; do
  not add locale-specific timers or redo async discovery just to translate existing data.
- **Overlay status**: A focused MAGI overlay reports a question-blocked program status,
  so terminal supervisors know the pilot is expected to act. Clear that state only when the
  overlay resolves.
- **Shortcut routing**: Use `pi.registerShortcut` for global cockpit gestures. Pi resolves
  conflicts with built-in keybindings and routes them through the active custom editor;
  raw terminal input interception is unnecessary for cockpit controls.
- **Mouse**: Components may handle normalized left-clicks locally. Keep click targets
  width-aware and preserve keyboard parity; do not enable global mouse tracking from this
  extension.
- **Title ownership**: Skip `ctx.ui.setTitle()` when `process.env.ORCA_PANE_KEY` is present
  so Orca's titlebar extension retains sole control.
- **Package manifest**: Keep `@earendil-works/pi-coding-agent` and `@earendil-works/pi-tui`
  in `peerDependencies` as `"*"` and in `devDependencies` for typechecking/testing. Never
  place host-provided Pi packages in `dependencies`.
- **Lifecycle**: `agent_start` begins active motion, `tool_execution_*` drives weapon and
  burst telemetry, `ui_prompt_*` drives authorization state, and `agent_settled` is the
  only final-idle/debrief boundary. `agent_end` is not a substitute: Pi may still retry,
  compact, or continue.
- **Failure boundary**: Observe `agent_before_settle` to distinguish an error outcome,
  then pass that fact into the pure debrief reducer. `agent_settled.aborted` remains the
  authoritative abort signal.
- **Shutdown hygiene**: Dispose scheduler timers, git poller, footer and terminal-input
  subscriptions, and remove any `process.on("exit", ...)` listener inside
  `session_shutdown`. Every async callback checks `disposed` before touching UI or state.
- **Visor width safety**: Keep fixed-column ASCII visor art strictly 1-column printable
  ASCII (`0x20..0x7e`); test every frame with both `.length` and `visibleWidth`.
- **Theme schema**: Keep `themes/nerv-eva.json` restricted to the exact top-level and
  `colors`/`vars`/`export` keys accepted by Pi's built-in themes.

## Performance Invariants

- Run zero synchronous subprocesses (`execSync`) and zero recursive directory walks inside
  `session_start`, event hooks, or `render()`.
- Keep startup synchronous work under 5 ms warm. Git, discovery, session listing, agenote,
  and other external work must be async, bounded, and disposable.
- Bound `UiScheduler` cadence by `MotionMode`: `rich` uses 60 ms active/burst and the
  configurable `piUi.ambientIntervalMs` idle interval (default 60 ms, valid 16–1000 ms);
  `eco` uses 100 ms active and zero idle intervals; `off` uses zero animation timers
  (the minute clock is allowed).
- Never call `tui.requestRender()` from `message_update` streaming token events. State
  changes that matter to the cockpit happen at stable lifecycle boundaries.
- Use precomputed ANSI palettes/ramps from `shared/theme.ts` and `SIN_LUT` from
  `shared/motion.ts`; no `Math.sin`, RGB conversion, filesystem I/O, or subprocesses in
  render loops.
- Keep width fitting O(1) in `fitAngularBorder` and `renderLivingBorder`. Memoize by all
  visible inputs, including appearance, width, phase bucket, state version, and async data
  version. Cached renders return the same array reference.
- Prefer one scheduler loop over several competing intervals. One-shot flash, boot, blink,
  and mood timers must be cancelled on mode changes and shutdown.

## Change Routing

- A new visual state needs a type, a pure state transition, a palette decision, a renderer,
  a width test, and a lifecycle trigger. Do not encode state by inspecting styled output.
- A new unit colorway belongs in `theme.ts` and palette tests, not in widget conditionals.
- A new animation belongs in `motion.ts` and the scheduler's existing tier; do not add a
  `setInterval` in a widget.
- A new Pi event or UI call belongs in `docs/pi-ui/PI-API.md` with the reason, guard, cleanup,
  and test harness shape before it is wired into `index.ts`.
- A new emotional line must be short enough for the narrow HUD, affirm pilot agency, and
  have a deterministic test at the state transition that emits it.
- New visible copy must add matching English, Simplified Chinese, and Japanese entries,
  keep dynamic Pi values unmodified, and add an all-locale width/meaning test.
- User-visible behavior changes update `README.md`, `docs/pi-ui/DESIGN.md`, and `CHANGELOG.md` in the
  same change. Keep one authoritative definition in the document closest to the behavior;
  use links instead of copying long specifications.

## Verification

Run the focused test first when iterating, then the complete gate:

```bash
bun run typecheck
bun test
bun run bench
```

The gate must pass before handoff. Inspect `git diff --check`, confirm no generated files
or dependency changes slipped in, and report any environment-only validation gap explicitly.

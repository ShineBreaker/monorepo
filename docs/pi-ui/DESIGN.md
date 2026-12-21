# `pi-ui` v3 — EVA Tactical Cockpit Design Specification

> **Identity**: NERV / MAGI Tactical Cockpit HUD for `pi` coding agent (`@earendil-works/pi-coding-agent` 1.9+).
> **Dual Mandate**: High emotional immersion ("piloting a mecha") + uncompromising zero-lag TUI performance.
> **Global authority**: the repository [global design guidelines](../DESIGN.md) take precedence over this file; this file only documents pi-ui's domain-specific application.

---

## 1. Aesthetic Identity & Visual Language

Manipulating an autonomous coding agent feels like piloting an Evangelion unit from an entry plug connected to MAGI: precise telemetry, live neural synchronization, crisp tactical alerts, and zero clutter.

- **Industrial Angular Framing**: Heavy box-drawing rails `┏━┓`, `┗━┛`, `┃`, `┣`, `┫` replace soft rounded borders, paired with tactical callout markers `▸`, `▌`, `//`, `::`, `▞▞`.
- **Disciplined Information Density**: Every symbol carries telemetry meaning. Negative space separates blocks cleanly; idle screens remain calm and legible.
- **Zero Ambiguous-Width Glyphs in Fixed Columns**: All mecha visor ASCII art uses strictly 1-column printable ASCII characters (`/\[]()_=-.|*!+^<>`), guaranteeing pixel-exact alignment across CJK terminals, Kitty, Ghostty, Foot, and tmux/herdr multiplexers.
- **Appearance-Aware Luminance**: Every unit preset provides distinct `dark` and `light` 24-bit ANSI tables precomputed at module load—never unreadable neon-on-white or dark-on-black.

---

## 2. Unit Color System (`shared/theme.ts`)

Four selectable unit callsigns, switchable live via `/eva <preset>` or the `/eva` MAGI overlay:

| Preset | Callsign | Primary Accent (Dark) | Secondary / Signal | Vibe |
| --- | --- | --- | --- | --- |
| `nerv` *(default)* | `NERV-HQ` | Signal Amber `#FF9500` | Phosphor Mint `#38E87E` / Crimson `#FF3B30` | Classic NERV command center |
| `01` | `UNIT-01` | Eva Violet `#B983FF` | Neon Bio-Green `#39FF88` | Test Type — Berserk / Awakening |
| `02` | `UNIT-02` | Vermilion `#FF4D3A` | Tactical Gold `#FFB800` | Production Model — Aggressive Strike |
| `00` | `UNIT-00` | Cobalt Cyan `#38BDF8` | Ice White `#E2E8F0` | Proto Type — Calm Precision |

Semantic status overrides take visual priority regardless of preset:
- **Nominal / Ok**: Phosphor green (`ok`)
- **Caution / Context ≥ 70% / Tool Warning**: Tactical amber (`warn`)
- **Pattern Red / Context ≥ 90% / Error**: Crimson alert (`danger`)
- **Awaiting Pilot (`ui_prompt_start`)**: Ice cyan (`frameAwaiting`)
- **Submit Impulse**: High-luminance flash (`frameFlash`, 260ms)

---

## 3. UI Surfaces & Component Architecture

### 3.1 Launch Briefing Header (`widgets/launch-header.ts`)
Displayed on `session_start` (`reason === "startup"` or toggled via `/eva header`); dismissed automatically on `agent_start` to return full vertical space to the transcript.

- **Instant `t=0` Render**: Zero typewriter animation delay—full tactical readout appears immediately on frame 1.
- **Responsive Layout**:
  - `width < 44`: Hidden (`[]`).
  - `44 <= width < 76`: Compact single-column tactical briefing card.
  - `width >= 76`: Dual-column NERV briefing panel (`maxWidth: 96`, top rail `┏━[ NERV // PI-COCKPIT ]━...━┓`).
- **Left Column**: Geometric EVA-PI block emblem, unit callsign badge, time-of-day sortie greeting (`NIGHT WATCH` / `DAWN SORTIE` / `MORNING OPS` / `AFTERNOON OPS` / `EVENING SHIFT` / `LATE-NIGHT SYNC`), active Core (`model` + `provider`), and `MAGI :: ONLINE`.
- **Right Column**:
  - `SYS.MODULES`: Context files count + bytes, tools, skills, local extensions, prompt templates (all discovered asynchronously).
  - `MAGI.KB`: Optional `agenote health` metrics with 10-cell signal bars (renders smoothly once async check settles).
  - `SORTIE.LOG`: Up to 3 recent project sessions via `SessionManager.list(cwd)` with `/resume` index hints.
  - `BRIEFING`: 3 rotated tactical tips from the cockpit pool.

### 3.2 Cockpit Editor (`widgets/cockpit-editor.ts`)
Subclasses `CustomEditor` (`{ paddingX: 0 }`) with immutable array slicing (`super.render(width).slice()`).

- **Top Rail**:
  - *Idle*: `┏━[ UNIT-01 ]━  pi-ui //  main ●2 ↑1 ━━━━━━━━━━ 02:22 ━┓`
  - *Engaging*: `┏━[ ▸ ENGAGING · 12s ]━ ⚡ bash(2) ━━━━━━━━━━ SYNC 94.2% ━┓`
  - *Awaiting Pilot*: `┏━[ ! AWAITING PILOT ]━━━━━━━━━━━━━━━━━━━━━ AUTH REQ ━┓`
  - *Pattern Red (ctx ≥ 90%)*: `┏━[ ▞▞ PATTERN RED ▞▞ ]━ CTX 92% ━━━━━━━━━━ 02:22 ━┓`
- **Bottom Rail**:
  - `┗━ DRIVE: BERSERK ━━━━━━━━━━━━━━━━━━━━━━━━━━━━ /eva · Tab ━┛`
- **Placeholder** (when empty and autocomplete hidden):
  - Wide (`>= 70`): `▸ ENTER DIRECTIVE  ( / cmd · ! shell · Tab drive · /eva hud )`
  - Narrow (`< 70`): `▸ DIRECTIVE  ( / · ! · Tab · /eva )`

### 3.3 Mecha Telemetry HUD (`widgets/mecha-hud.ts`)
Mounted via `ctx.ui.setWidget("pi-eva-hud", ..., { placement: "belowEditor" })`. Supports three layouts (`full`, `compact`, `minimal`):

- **`full` (default, 4 lines)**:
  - **Left Telemetry Block**:
    1. `CORE ` — `modelName` (`provider`) + `DRIVE` (`OFF | MIN | LOW | STD | HIGH | OVERDRIVE | BERSERK`)
    2. `LCL  ` — 1/8 sub-block precision bar (`makeFineBar`) + `pct% / window` + `BLUE | AMBER | RED` pattern badge
    3. `SYNC ` — `XX.X%` (or `400.0% BERSERK` when `max` drive + high sync/streak) + `T+ duration` + `turnsT / ops`
    4. `COMMS` — `▸ <Bridge Voice / Pilot Telemetry Line>`
  - **Right 10×4 Pure-ASCII EVA Visor**:
    - `standby` (with rare 180ms blink), `locked` (on directive submit), `engaging` (2-frame active scanner when animated), `victory` (sortie complete), `caution` (context 70–89% or tool error/abort), `critical` (context ≥ 90%), `awaiting` (UI prompt active).
  - **Width Adaptation**: `< 14` hidden; `14..33` visor only; `>= 34` telemetry + visor with strict `visibleWidth(line) <= width`.
- **`compact` (1 line)**:
  - `▌ UNIT-01 │ model · BERSERK │ LCL ████░░ 42% │ SYNC 88.4% │ T+ 12m │ Comms`
- **`minimal`**:
  - Hidden (`[]`) for distraction-free focus while keeping the Cockpit Editor active.

### 3.4 MAGI Diagnostic & Control Overlay (`widgets/magi-overlay.ts`)
Launched via `/eva`:
- Displays MAGI Triad consensus (`MELCHIOR-1`, `BALTHASAR-2`, `CASPER-3`), full sortie telemetry (turns, ops, errors, clean streak, peak sync, token/cost totals, git branch/dirty/ahead-behind, context window), and interactive hotkeys:
  - `1` `NERV-HQ` · `2` `UNIT-01` · `3` `UNIT-02` · `4` `UNIT-00`
  - `c` cycle layout (`full` → `compact` → `minimal`)
  - `m` / `a` cycle motion fidelity
  - `h` toggle launch header
  - `l` cycle language (`English` → `简体中文` → `日本語`)
  - `Esc` / `q` / `Enter` close

### 3.5 Hidden Thinking Label & Footer
- `ctx.ui.setHiddenThinkingLabel("MAGI // INTERNAL DELIBERATION...")`
- `ctx.ui.setFooter(...)` returns empty `[]` while subscribing to `footerData.onBranchChange()`.
- `ctx.ui.setWorkingVisible(false)` eliminates the duplicate default working row.

---

## 4. Emotional Value Engine (`shared/telemetry.ts`)

1. **Neural Sync Ratio**:
   - Initializes at `42.0%`.
   - Rises smoothly on pilot directive submission (`+3.5%`), turn progression (`+1.5%`), successful tool execution (`+2.2%`, amplified slightly by consecutive clean streaks), and clean sortie settlement (`+4.0%`).
   - Dips on tool error (`-8.5%`, resets clean streak) or pilot abort (`-6.0%`), floored at `25.0%`, capped at `99.9%` normally.
   - **Berserk Easter Egg**: When `thinkingLevel === "max"` AND (`syncRatio >= 88.0` OR `streak >= 4`), displays **`400.0% BERSERK`** in crimson/violet overdrive!
2. **Tactical Bridge Comms**:
   - Concise, non-intrusive, contextual single-line voice feedback reacting to:
     - Sortie launch & late-night watch (`00:00–05:00`: subtle care check-in without nagging).
     - Active weapon/tool class (`bash` → recoil telemetry, `edit`/`write` → armor patch, `read`/`grep`/`find`/`ls` → MAGI recon sweep).
     - Tool errors (`A.T. Field interference`), user abort (`Emergency plug ejection confirmed`), model/drive shifts, and clean streaks.
3. **Sortie Debrief Notifications**:
   - Long sorties (`>= 15s` by default): `✓ Sortie complete (<dur>, <ops> ops) · Sync <ratio>%`
   - Short sorties: `✓ Target neutralized (<dur>)`
   - Aborted sorties: `! Emergency plug ejected (<dur>)`

---

## 5. Pi 1.9+ API Integration Map

| Capability | Pi API Used | Notes |
| --- | --- | --- |
| Startup briefing | `ctx.ui.setHeader` | Cleared on `agent_start` |
| Cockpit input frame | `ctx.ui.setEditorComponent` + `CustomEditor` | Copies `super.render(width)` before editing |
| Mecha HUD | `ctx.ui.setWidget("pi-eva-hud", ..., { placement: "belowEditor" })` | 3 responsive layouts |
| Empty footer + branch events | `ctx.ui.setFooter` + `footerData.onBranchChange` | Disposes subscription cleanly |
| Suppress duplicate spinner | `ctx.ui.setWorkingVisible(false)` | CockpitEditor owns working rail |
| Collapsed thinking label | `ctx.ui.setHiddenThinkingLabel(...)` | MAGI flavor |
| Terminal title | `ctx.ui.setTitle(...)` | Skipped when `ORCA_PANE_KEY` is set |
| MAGI overlay | `ctx.ui.custom(..., { overlay: true })` | Uses injected `keybindings` |
| Appearance awareness | `theme.appearance`, `theme.colors` | Cache invalidated on `invalidate()` |
| Lifecycle hooks | `session_start`, `input`, `agent_start`, `turn_start`, `turn_end`, `tool_execution_start`, `tool_execution_end`, `message_end`, `agent_settled`, `ui_prompt_start`, `ui_prompt_end`, `model_select`, `thinking_level_select`, `session_info_changed`, `session_compact`, `session_tree`, `session_shutdown` | Never calls `requestRender()` on `message_update` |
| Theme package export | `themes/nerv-eva.json` via `package.json` `pi.themes` | Strict schema matching `dark.json` |

---

## 6. Living Motion System (`shared/motion.ts` & `shared/scheduler.ts`)

Every animated surface draws from precomputed 256-entry sine tables (`SIN_LUT`) and precomputed `EvaPalette` color ramps—zero `Math.sin` or RGB parsing inside `render()`.

### 6.1 Motion Fidelity Tiers (`MotionMode`)
- **`rich` (default on local interactive TTY)**:
  - *Active / Burst* (`engaging`, 1.8s `launchBoot`, 360ms `shockwave`, 2.5s `victory`, open `/eva` overlay, active gauge tween): **60ms (~16.6 FPS)** single interval.
  - *Idle Ambient Breath*: one interval configured by `piUi.ambientIntervalMs`, default
    **60ms (~16.6 FPS)** and valid from **16–1000ms**. It drives subtle phosphor breathing,
    Braille sine-wave drift, gliding rail specular glints, and organic visor blinks.
- **`eco`**:
  - Active/Burst at **100ms (10 FPS)**; idle uses **0 periodic intervals** (minute-boundary clock + rare one-shot blink only).
- **`off`** (`PI_UI_ANIMATIONS=0`, SSH, CI, non-TTY, or `/eva off`):
  - Zero animation timers; crisp static gradient art.

### 6.2 Motion Primitives
1. **Sub-Pixel Braille Harmonic Oscilloscope (`renderBrailleWave` / `renderDualRowOscilloscope`)**:
   - Uses `2×4` Unicode Braille dot matrices (`0x2800`) to render smooth sub-character waveforms in `MechaHud` (14-col single row; 6-col pulse in `compact`), `LaunchHeader` (22-col dual-row twin waves), and `MagiOverlay` (32-col dual-row twin waves).
   - Waveform shape reacts directly to cockpit state: `calm` sine (idle), `harmonic` dual-resonance (engaging), `pulse` surge (500ms on tool start), `erratic` jagged glitch (caution/error), `berserk` high-frequency overdrive, `victory` harmonic shimmer.
2. **Living Phosphor Rails (`renderLivingBorder`)**:
   - `breath`: calm ambient luminance + slow specular glint across idle borders.
   - `energy`: 5-cell traveling phosphor comet gliding along active `engaging` and `launchBoot` borders.
   - `shockwave`: 360ms dual-front symmetric ignition ripple expanding outward from center on pilot submit (`input`).
   - `hazard`: scrolling `▞━` Pattern Red chevrons when context saturation hits `>= 90%`.
   - `beacon`: steady cyan pulse during `awaiting` pilot authorization.
3. **Two-Tone Multi-Frame Animated Visor (`widgets/mecha-hud.ts`)**:
   - Multi-frame 10×4 pure-ASCII sequences (`standby` 6f, `locked` 3f, `engaging` 8f optical scanner, `victory` 6f, `caution` 4f, `critical` 4f, `awaiting` 4f) painted in two tones: metallic armor shell (`visorShell`) + breathing luminous optics (`visorGlow` / semantic highlight).
4. **Live MAGI Triad LEDs & Thermal LCL Gauge**:
   - `M▪ B▪ C▪` sequential boot ignition (`0 / 220 / 440ms`) and independent consensus voting flickers during `engaging`.
   - `renderThermalLclBar`: 1/8 sub-block precision bar mapped across `lclGradient` with leading meniscus shimmer.
5. **Smooth Gauge Tweening & Snappy Comms Reveal**:
   - `displayedSync` eases smoothly toward `syncRatio` on each tick; `formatCommsReveal` decodes new bridge lines over 180ms with a crisp `▓░` cursor lock-in.

---

## 7. Performance Architecture & Budgets

| Metric | Target Budget | Mechanism |
| --- | --- | --- |
| Sync `session_start` setup | `< 5.0 ms` (warm) | Zero `execSync`, zero sync directory scans; all external probes async |
| Cached widget `render()` | `< 0.01 ms` | `(state.version, width, ...)` memoization returning same `readonly string[]` |
| Animated cold `MechaHud.render()` | `< 0.08 ms` | `SIN_LUT` + color-run grouping (`< 0.15%` CPU at 16.6 FPS) |
| Active keystroke `CockpitEditor.render()` | `< 0.15 ms` | O(1) `renderLivingBorder` + `(width, railKey)` border memoization |
| Git polling overhead | 1 async `execFile` / 4–8s | `git status --porcelain=v2 --branch` with in-flight guard & non-repo pause |
| Per-frame palette work | `0 runtime ramp construction` | 8 precomputed `EvaPalette` LUTs with pre-built ramps (`4 presets × 2 appearances`) |

---

## 8. Emotional Direction & Pilot Care

The cockpit makes effort feel witnessed without pretending to be human, making promises,
or taking credit from the pilot. Its emotional arc follows the operation, not a random
dialogue wheel:

| Moment | Emotional aim | Visual voice | Copy contract |
| --- | --- | --- | --- |
| Idle | Calm readiness; give room to think | Quiet breathing rails, open visor, low-density telemetry | One short invitation at most; no nagging |
| Directive received | Make the pilot feel heard and in control | Brief flash, outward shockwave, locked optics | Confirm receipt and partnership, never praise before work begins |
| Active reasoning | Focus and competent companionship | Engaging scanner, harmonic wave, live weapon badge | Reassuring, specific to progress; never claim a tool has succeeded before its result |
| Permission prompt | Make the decision explicit and safe | Cyan awaiting beacon and `AWAITING PILOT` label | State that the pilot's authorization is needed; preserve the exact prompt title when available |
| Context caution | Reduce uncertainty without shaming | Amber LCL, readable percentage, stable rails | Explain the condition and next useful action; avoid countdown pressure |
| Context critical | Immediate clarity without panic | Crimson `PATTERN RED`, hazard rail, explicit percentage | Surface the actionable compaction path; keep the editor usable |
| Successful settlement | Recognize the completed work | Finite, non-blocking victory shimmer; restored idle cadence | Celebrate the result and measurable work, then return space to the pilot |
| Abort | Affirm agency and safe return | Brief caution, then a calm recovery state | Confirm cancellation neutrally; never frame stopping as failure |
| Agent error | Be honest, then stabilize | Amber/caution recovery, never victory | State that the run faulted, reassure that the cockpit is safe, and leave room to retry |
| Late-night session | Gentle awareness | Same calm hierarchy; no extra animation | A subtle check-in only; never demand a break or repeat it persistently |

### Copy Design Rules

- Keep each comms line useful when read once and short enough to truncate cleanly in the
  narrow HUD. The line is a status surface, not a chat transcript.
- Tie language to a real state transition. Tool names, errors, permission titles, and context
  levels come from Pi state; flavor never fabricates progress or capability.
- Give pilot agency the final word. An abort is a successful exercise of control, not a
  blemish on Sync Ratio or a reason to scold.
- Rotate only among deterministic, bounded lines keyed to state counters. Never call random
  generators inside render functions or on every scheduler tick.
- Use motion as punctuation. Success and submit bursts are finite; idle ambience stays slow;
  nothing loops at burst cadence without active work, a tween, or an open overlay.
- Every new line/state has tests for its triggering reducer and its semantic visible label.

## 9. Interaction & Host Integration

### Pilot Controls

| Input | Result | Parity / fallback |
| --- | --- | --- |
| `/eva` | Open the MAGI system diagnostic | Always available in TUI |
| `Alt+E` | Open the same MAGI diagnostic from the editor | Registered through Pi shortcut API, subject to built-in conflict resolution |
| `1`–`4` | Select NERV, UNIT-01, UNIT-02, UNIT-00 | Matching unit badges accept left-click |
| `c` | Cycle full → compact → minimal | Control row accepts left-click |
| `m` / `a` | Cycle motion fidelity | Control row accepts left-click |
| `h` | Toggle launch briefing | Control row accepts left-click |
| `l` | Cycle English → Simplified Chinese → Japanese | Language control accepts left-click |
| `/eva lang en|zh|ja|auto` | Set session language; `auto` resolves system locale | Command completion offers all values |
| `Esc` / `q` / `Enter` | Close MAGI and return focus to the editor | Same close lifecycle |

The overlay is Pi's focused `ctx.ui.custom` component in overlay mode. It declares a
question-blocked status while open so a terminal supervisor can represent the pilot's
expected action. It closes that status through Pi's `done()` lifecycle. The extension does
not enable global mouse tracking; it handles normalized click events only when Pi delivers
them. Keyboard remains a complete, equivalent control path.

Use only the extension's public host contract: `setHeader`, `setFooter`, `setWidget`,
`setEditorComponent`, `custom`, `registerShortcut`, documented lifecycle events, theme
appearance, and supported context-usage getters. Host internals are not extension APIs.
`agent_before_settle` identifies an error outcome; `agent_settled` owns final success/abort
debrief because Pi may retry or compact between `agent_end` and final settlement.

### Feedback Integrity

- `agent_settled.aborted` wins over any stale error flag. An abort never receives victory
  treatment.
- `agent_before_settle.outcome === "error"` yields an error debrief, warning/caution mood,
  a recovery message, and no success burst.
- Tool errors update operation telemetry as soon as they settle; they do not force the
  entire sortie into failure if Pi successfully recovers and later settles normally.
- Context-critical semantics outrank a generic caution mood. Always preserve the explicit
  `PATTERN RED` label and percentage.
- Close/reload/shutdown clears the overlay and every timer/subscription that owns animation
  or external data.

## 10. Responsive, Accessible Composition

### Width Budget

| Width | Launch briefing | Telemetry HUD | Editor / MAGI |
| --- | --- | --- | --- |
| `< 14` | Hidden | Hidden | Pi editor remains the primary surface |
| `14..33` | Hidden | ASCII visor only in full mode | No horizontal rail may exceed terminal width |
| `34..43` | Hidden | Compact telemetry + visor | Keep only high-value state labels |
| `44..75` | Single-column briefing | Normal selected HUD layout | One-line controls can collapse; truncate labels before frame corners |
| `76..95` | Dual-column NERV briefing | Normal selected HUD layout | Preserve a clear telemetry/editor gap |
| `>= 96` | Briefing caps at 96 columns | Normal selected HUD layout | Additional columns remain negative space, not filler |

Every line is measured with the host `visibleWidth` implementation, including wide glyphs
and ANSI escapes. Never use JavaScript string length as a terminal-column measure except for
fixed 1-column ASCII visor frames. Resize and theme changes invalidate every render cache.

### Readability

- Every semantic color is paired with a word or numeric value (`RED`, `AMBER`, `BLUE`,
  `AWAITING PILOT`, `SYNC`, `%`). Color alone never carries a safety-critical signal.
- Build both light and dark palettes ahead of time. Test bright backgrounds explicitly;
  dark-terminal neon colors are not reused blindly on a light theme.
- Keep visor borders fixed to 10 ASCII columns. Nerd Font glyphs appear only in flexible
  labels and always have the existing ASCII fallback.
- The `off` mode remains a complete, still-readable interface: no essential label,
  telemetry value, or state transition depends on animation.
- The compact and minimal modes remove optional detail in order, never the editor or Pi's
  own prompt/authorization surface.

## 11. Quality Gates & Performance Budgets

These budgets are acceptance gates, not goals to trade away for extra ornament:

| Measurement | Acceptance | Measurement path |
| --- | --- | --- |
| Warm TUI `session_start` | `< 5 ms` | `bun run bench` mock lifecycle |
| Cached HUD/header render | `< 0.01 ms` average | `bun run bench` 5,000-iteration microbench |
| Animated HUD cold render | `< 0.12 ms` average | `bun run bench` with changing animation phase |
| Animated header cold render | `< 0.25 ms` average | `bun run bench` with changing animation phase |
| Editor keystroke render | `< 0.15 ms` average | `bun run bench` changing editor text |
| Terminal width | `visibleWidth(line) <= width` for every surface | Widget tests at narrow, breakpoint, and wide widths |
| Cached output | Same readonly array reference until key changes | Widget cache tests |
| Motion timers | Rich 60 ms active/burst; configurable ambient interval (default 60 ms, 16–1000 ms); eco 100 ms active and 0 periodic idle; off 0 animation timers | Scheduler tests and mode transitions |
| External process work | Async, bounded, deduplicated, disposed | Poller/bridge tests and lifecycle review |
| Release verification | Typecheck + full tests + benchmark all pass | `bun run typecheck && bun test && bun run bench` |

If a visual upgrade exceeds a budget, first profile and reduce repeated work, color runs,
width scans, cache misses, and invalidation churn. Preserve its visible state and semantic
content. Do not solve a performance regression by deleting an expressive feature without
first measuring its hot path.

## 12. Collaboration & Change Checklist

For any change to the product's visible contract:

1. Name the pilot moment and user-visible result before editing code.
2. Trace its source through Pi event → pure reducer → widget → cache key → scheduler.
3. Confirm the API in the installed public declaration and add its cleanup owner.
4. Add tests for the state transition, width, cache/immutability, and interaction if relevant.
5. Update this design contract, `AGENTS.md` when the contributor workflow changes,
   [README.md](../../apps/agents/pi-ui/README.md) for operator behavior, and [CHANGELOG.md](../../apps/agents/pi-ui/CHANGELOG.md) for
   released/unreleased product changes.
6. Run the complete typecheck, test, and benchmark gate. Use tmux or a real terminal to
   inspect visually when geometry, density, animation, or focus behavior changes.
7. Report observed metrics and terminal conditions, not an unverified claim of perfect
   rendering. Keep each change focused so later agents can attribute regressions.

The cockpit is at its best when it feels astonishing and effortless at the same time:
every effect earns its frame, every label earns its column, and every successful or failed
operation leaves the pilot clearer and more in control.

## 13. Localization & Copy Contract

`shared/i18n.ts` is the single catalog for cockpit-owned copy in English (`en`), Simplified
Chinese (`zh`), and Japanese (`ja`). The locale is explicit state on `CockpitState`; do not
read environment variables or settings in a render loop. Startup reads `piUi.language`
(`en`, `zh`, `ja`, or `auto`), where auto follows `LC_ALL`, `LC_MESSAGES`, `LANG`, then
`LANGUAGE`, and falls back to English for unsupported system locales. `/eva lang` applies a
session-only change; setting the config field makes a preference persist across sessions.

The same locale controls editor rails/placeholders, HUD and MAGI labels, briefing headings
and tips, bridge comms, duration formatting, error/success debriefs, notifications, command
help, and the collapsed-thinking label. A language change updates current copy immediately,
preserves the selected briefing tips, and never restarts discovery, the scheduler, or the
agent. Do not translate Pi-provided values such as model/provider/tool names, filesystem
paths, or authorization prompt titles: translate the framing, not the pilot's task.

The CJK terminal-column rule is strict: use Pi's `visibleWidth` for measurements and
`fitExactWidth`/`truncateToWidth` for composition. JavaScript string length is not a display
width. Every locale must pass widget width tests at narrow, breakpoint, and wide sizes; new
catalog entries must be present in all three locales and include interpolation/meaning tests.

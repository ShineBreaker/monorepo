# User Guide

This guide covers installation, first-run onboarding, DSH authentication, daily desktop companion controls, the terminal UI (`--tui`), CLI commands, and Wayland compositor integration.

## Installation

Prerequisites for running the app:

- A Wayland compositor supporting `wlr-layer-shell` (verified on **niri**)
- A local [DeepSeek Harness](https://github.com/deepseek-ai) (`dsh web`) installation

### Release packages (Linux x86_64)

Download the artifacts from [GitHub Releases](https://github.com/ShineBreaker/monorepo/releases) and verify `sha256sum -c SHA256SUMS` first. See [Release & Versioning](RELEASE.md) for the supported systems and artifact details.

```sh
sudo apt install ./dsh-glance_<version>_amd64.deb          # Ubuntu 26.04+
sudo dnf install ./dsh-glance-<version>-1.x86_64.rpm       # Fedora 44+
chmod +x dsh-glance-<version>-x86_64.AppImage && ./dsh-glance-<version>-x86_64.AppImage
```

### GNU Guix

Requires [GNU Guix](https://guix.gnu.org/) with `cargo-inputs-from-lockfile` support. Build or install using `just` (see [Development Guide](DEVELOPMENT.md) for development builds):

```sh
just app-build          # Build release binary to target/release/dsh-glance
just pkg-build          # Build Guix package via modules/monorepo/packages/dsh-glance.scm and print $out
just pkg-install        # Install into your active Guix profile (~/.guix-profile)
```

The Guix package installs `$out/bin/dsh-glance` (wrapped with GTK, WebKit, locale, GStreamer, and gdk-pixbuf environment paths), `$out/share/applications/dsh-glance.desktop` (`Exec` launches `--open-main`), and `$out/share/dsh-glance/plugin/` (pure-JS DSH settings plugin).

### Build from source

On other modern Linux distributions (Ubuntu 26.04, Fedora 43/44, and similar stacks with GTK 4.20+ and GStreamer 1.26+), install the dependencies listed in [docs/RELEASE.md](RELEASE.md) and run `just app-build` (or `cargo build --release --locked`). No Guix is required. `just pkg-deb`, `just pkg-rpm`, and `just pkg-appimage` build packages from the release binary on their target systems.

Packaged binaries run directly in a normal shell without `guix shell`. To give your launcher a custom icon, place an icon under `share/icons/hicolor/...` and add `Icon=` to the desktop entry.

## First-Run Onboarding

On first launch (before onboarding is completed), `dsh-glance` opens the main window directly to a 5-step setup wizard—even if `main_window.open_on_startup = false`:

1. **Welcome**: Introduces the desktop companion and main workspace window.
2. **Plugins & Assets**: Auto-detects status and lets you toggle:
   - **dsh-glance settings plugin**: Adds the *Desktop Companion* settings panel in DSH and auto-syncs `dsh web` login credentials on startup (`dsh plugin --profile web add ...`). If broken local bundle links block installation, a cleanup action removes them first.
   - **Pet assets**: Downloads `dsh-pet` v0.4.14 artwork directly from npm (via jsDelivr) into `${XDG_DATA_HOME:-~/.local/share}/dsh-glance/pet-assets` without installing the `dsh-pet` web plugin (so you won't get a duplicate pet inside the web UI). Once downloaded, the native desktop pet activates automatically.
3. **Connect to DSH**: If the settings plugin is installed, restarting `dsh web` automatically syncs the startup line; click **Check again** to retry, or expand **Paste startup line manually** to paste `dsh web: http://…/?token=…` or the URL directly.
4. **Controls**: Quick overview of badge/pet gestures, system tray, shortcuts, and settings.
5. **Finish**: Opens DSH immediately if connected, or lands on the standalone connection page waiting for credentials.

One-time UI state (`onboarding_completed` and `widget_hint_shown`) is stored separately in `${XDG_CONFIG_HOME:-~/.config}/dsh-glance/ui-state` so `config.toml` stays clean.

## Authentication & Login Flow

`dsh web` generates an ephemeral launch token on startup and prints a startup line (`dsh web: http://127.0.0.1:3080/?token=…`). `dsh-glance` authenticates like another browser:

1. **Automatic sync (DSH 0.3.0+ with plugin)**: When `dsh web` starts, the installed `dsh-glance` plugin listens to `webserver/entry-url` and atomically writes the launch URL to `${XDG_CONFIG_HOME:-~/.config}/dsh-glance/launch-url` (`0600`).
2. **Manual paste (without plugin or on DSH 0.2.2)**: Paste the startup line into the connection screen, or write it to `${XDG_CONFIG_HOME:-~/.config}/dsh-glance/launch-url` (`0600`).
3. **Persistent session**: `dsh-glance` exchanges the launch URL once (`GET` without following redirects) and stores the signed DSH session cookie (`0600`) in `${XDG_CONFIG_HOME:-~/.config}/dsh-glance/session`. This cookie remains valid across `dsh web` restarts.

If credentials are missing, unreadable, or rejected (`401`), the main window transitions straight to the connection screen instead of wasting retries, and automatically reconnects as soon as `launch-url` or `session` appears or updates on disk.

Security boundaries:
- Never reads `$DSH_HOME/.credentials.yaml` or scrapes `dsh web` logs/stdout.
- Masks tokens in all log output and `--status` reports.
- `DSH_URL` overrides `dsh.url`; `DSH_HOME` overrides `dsh.home` (default `~/.dsh`).

## Desktop Companion & Controls

`dsh-glance` runs as a single background instance (`org.dsh.Glance`) with a native `gtk4-layer-shell` companion—either a minimal translucent floating badge or an animated native desktop pet when pet assets are present.

| Action | Floating Badge | Native Desktop Pet |
| :--- | :--- | :--- |
| **Short left-click** | Toggle Quick Prompt panel | Toggle Quick Prompt + click animation / wake from sleep |
| **Hold & drag** (`widget.long_press_ms`, default 280 ms) | Move freely; persists `widget.pos_x/pos_y` | Drag / throw / sling with physics; persists `[pet.positions.<id>]` |
| **Drop local files** | Opens Quick Prompt with absolute paths attached as text | Same |
| **Right-click** | Open main window, Reset to bottom-right, Reconnect, Quit | Plus Actions, Sleep/Wake, Reset position, Reload config, About |

### Quick Prompt Panel
- `Enter` sends a new session prompt (`session/create` + `session/prompt`, using the first dropped file's parent directory as `cwd` if files are attached).
- `Shift+Enter` inserts a newline; `Esc`, clicking the close button, or clicking outside dismisses the panel.
- Text and attached paths stay intact while sending and are preserved with an error message if submission fails.

### Session Notifications (Toasts)
- **Needs input / Error**: Sticky native toast beside the companion until dismissed or clicked.
- **Done**: Auto-dismisses after `widget.done_toast_secs` (default `6` seconds; `0` disables).
- Clicking any toast opens the main window and jumps straight to that session.

### Main Window & System Tray
- **Main window**: Loads WebKit6 lazily on first open. Closing (`Ctrl+W` or compositor close) hides the window; after `main_window.idle_destroy_secs` (default `600` seconds), WebKit processes are destroyed to reclaim memory.
- **Main window shortcuts**: `Ctrl+W` hide · `F5` / `Ctrl+R` reload · `Ctrl+=` / `Ctrl+-` / `Ctrl+0` zoom.
- **System tray**: Exposes a `StatusNotifierItem` + `DBusMenu` icon (`dsh-glance`). Left-click opens the main window; right-click offers *Open main window*, *Quick prompt*, *Reconnect*, and *Quit dsh-glance*.
- **Colors & theme**: In the DSH WebUI settings panel, *Desktop Companion → Advanced → Colors & theme* offers a palette (`default`, `nord`, `solarized`, `gruvbox`, `onedark`, `github`, `custom`) and a 16-color custom JSON array (used when the palette is `custom`). Saving applies the palette to the DSH main UI immediately, without reload. The native GTK surfaces (badge / pet / status pages) keep the system theme and do not follow these colors in this release, so the three surfaces are not guaranteed to match exactly. Transparent-background tinting follows the palette on the next theme change; a restart is required for the window-level transparency setup itself.

## Terminal UI (`--tui`)

`dsh-glance --tui` opens a Rust terminal UI in the current terminal. It is the same binary as the desktop companion, but starts before any GTK/WebKit initialization: it needs no `DISPLAY` or `WAYLAND_DISPLAY`, does not register the GTK single-instance application, and can run alongside the desktop daemon (and alongside other `--tui` sessions). It talks directly to the DS-Bot local API, so you do **not** need to open the DSH WebUI or the main window to use it.

### Prerequisites and startup

1. Enable the DS-Bot local API (it is off by default): in DS Bot go to **Settings → Connection → API**, enable the API, and create an access token with `read` and `message` scopes; add the high-risk `approval` scope if you want to answer tool approvals from the TUI (`read` covers the bot list, history, run lookup and stream resume; `message` covers sending, cancelling, and question answers; `approval` is additionally required for approval actions).
2. Provide the endpoint and token in any of the existing ways: `pet.ds_bot_endpoint` and `pet.ds_bot_token` in `config.toml`, `DS_BOT_API_ENDPOINT` and the DS-Bot token environment variable, or an endpoint discovered from `bot/api-endpoint.json` under a candidate DSH home (`dsh.home`, `DSH_HOME`, `~/.local/share/dsh`, `~/.dsh`, `~/.ds-bot`). Endpoints must be loopback `http://` (`127.0.0.1`, `localhost`, or `[::1]`). `pet.ds_bot_enabled` is **not** required — it only controls the desktop pet's quick-prompt binding. `pet.ds_bot_id` is used as the preferred bot.
3. If `config.toml` is missing, the TUI does **not** create or write it; it falls back to environment variables and candidate DSH homes and shows a non-blocking notice when that succeeds. If the endpoint or token is missing/invalid, or the config is unreadable/invalid, the TUI opens a full-screen localized error with guidance and never silently falls back to a native DSH session. Token values are never printed to the terminal or logs.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY dsh-glance --tui
```

- stdin and stdout must both be an interactive TTY; otherwise it prints a localized error and exits `1` (no raw mode, no OSC sequences).
- `--tui` must be the first argument and the only argument. Extra arguments (`--tui --open-main`, repeated `--tui`, …) exit `2` with a localized usage error before entering raw mode. Existing calls whose first argument is not `--tui` keep the old behavior (`--open-session --tui` still treats `--tui` as a session id).

### Screen and workflow

- The screen mirrors the opencode session view: there is no top status bar. On terminals wider than 120 columns a 42-column right sidebar is docked with a raised surface showing the selected bot name/status, a **Bots** section with the two-line bot list (display name + `[main]` tag; status · id · role), and connection state/endpoint in its footer; narrower terminals hide it and `Ctrl+B` opens the same sidebar as a right-side overlay over a dimmed main pane (Esc or `Ctrl+B` closes it). The main chat column keeps 2-column side margins and contains the conversation stream, an opencode-style prompt box (left `┃` border, top padding, multiline textarea, meta row `bot · status  DS-Bot`, and `╹▀` bottom edge), and a one-line footer with connection state/endpoint on the left and opencode-style key hints on the right (key names bright, actions muted). User messages are full-width raised blocks with a heavy accent left border and one blank row above and below; assistant Markdown is indented 3 columns with a `bot · DS-Bot` meta line (or `bot · Generating…` while streaming); system entries are muted and errors use the error color. `F1` opens Help with the full key list, endpoint (without token), OSC status, and known limits.
- On startup the TUI checks `GET /v1/health` and `GET /v1/bots` (retrying transient network/429/5xx errors up to 3 times with 1/2/4 s delays; 401/403/400/404/409 fail immediately with localized guidance). The preferred bot is matched by `id`, then name; if not found the first bot is selected with a notice. An empty bot list shows an empty state and hint.
- Selecting a bot loads its history (`GET /v1/bots/{id}/messages?limit=200`). The first page must finish (success or failure) before sending is enabled; a failed history load still allows sending and shows the error with a **Ctrl+L** retry hint. `PageUp` at the top of the conversation loads an older page when a cursor exists (also allowed while a run is streaming). History entries and the live stream are merged into one conversation using stable entry IDs; multi-block replies sharing one event `seq`, different history parts reusing `seq`, structured `answer`/`event`/`post` entries, and attachment-only rows are preserved (attachments show only a localized count hint). `Ctrl+L` starts a fresh history epoch so in-flight first/earlier page responses from before the reload are discarded.
- **History is DS-Bot's long-lived bot conversation history, not a native DSH session.** The TUI does not create, restore, or pretend to restore a DSH native session; it also does not download attachments (a localized attachment count hint is shown).
- Type a message and press `Enter` to send it to the selected bot (`POST /v1/bots/{id}/messages` with `stream: true`); `Shift+Enter`, `Ctrl+Enter`, `Alt+Enter` or `Ctrl+J` inserts a newline without sending, and the prompt box grows with wrapped input rows (up to `max(H/3, 6)`) while keeping the cursor row visible. The user message and a streaming assistant entry appear immediately; SSE `delta` chunks are appended as they arrive. Only one run is active at a time: while it is running you cannot send again or switch bots with `Tab`/`Shift+Tab` (cancel first with `Ctrl+X`).
- When a run finishes: `run.completed` finalizes the assistant text (`done` in OSC), `run.failed` keeps the partial text and appends a redacted error entry (`error` in OSC), and `run.stopped` appends a stopped/cancelled system entry (`idle` in OSC). A run recovered after a host restart as `needs_verification` (or its `run.needs_verification`/`GET /v1/runs/{id}` snapshot) is treated as a terminal failure so the server-provided error is shown and the UI does not hang on keepalives. A broken stream queries `GET /v1/runs/{id}` before every retry and resumes automatically with `Last-Event-ID`; a frame that fails to parse does not advance the cursor, so it remains replayable. If it still cannot complete, `Ctrl+R` resumes a resumable interrupted run manually. If a cancellation happens before a `runId` was received, only the local stream is aborted (the server-side run may still be running; the UI adds a system entry).
- Approvals and questions arrive as `human.required` and open a modal:
  - **Approval**: choose Allow/Reject (starts on Reject; `↑`/`←`/`k` select Allow, `↓`/`→`/`j` select Reject) and press `Enter` to send `{actionId, choice: "allow" | "reject"}`. Submitting shows a waiting state and ignores repeated presses; the modal stays open until the server responds or `run.resumed` arrives. Requires the `approval` scope on top of `message`; a missing scope shows 403 `api/scope-required` guidance.
  - **Question**: pick an option (`↑`/`↓`/`j`/`k`) and press `Enter` to answer with `{actionId, answer: {"selected": [...]}}`, or pick *Custom answer…* and type a non-empty answer (`Enter` sends `{actionId, answer: {"custom": "..."}}`; `Esc` returns to the option list). Empty custom answers are not sent. v1 sends a single selected option; whether a custom answer is allowed is decided by the server (a 400 `api/invalid` is shown).
  - **External-only**: `secret`, `browser_hold`, `view`, privacy/local approvals, and any `canRespondViaApi: false` action cannot be answered through the API. The modal says to handle it in the desktop, mobile, or web interface (or the DS Bot interface for `view`), has no submit action, and never fakes success; `Enter` only repeats that notice. `Esc` closes the modal while the pending action remains (`Ctrl+A` reopens it). The OSC status stays `blocked`.
  - While any modal is open, `Ctrl+X` still cancels the active run. `Esc` only closes a modal or Help; it never quits or cancels the stream. `Ctrl+Q` asks you to close the modal/Help first. `q` is an ordinary character typed into the input, not a quit key. A visible modal takes keyboard priority over Help (including when Help was open before `human.required` arrived); repeating the same `actionId` only updates the modal and does not reopen one closed with `Esc` (`Ctrl+A` reopens it), while a new `actionId` replacing a pending action clears any stuck submit lock so the new modal can be answered.
- API errors are shown locally with a title, redacted detail, and guidance: 401 (token invalid/expired/revoked), 403 (`api/token-paused`, `api/scope-required`, `api/target-forbidden`, `api/action-not-permitted`, generic forbidden), 404 (bot/run not found), 409 (`run/stale-action` / `run/not-waiting`; responding clears the stale pending/modal), 400 (`api/invalid`), 429 (retry later; no delay seconds are shown), 503 `bot/read-only`, other 5xx, network, protocol, and configuration/binding errors. Server error text is token-redacted.

### Keys

| Context | Keys | Action |
| :--- | :--- | :--- |
| Any state (including modals, Help, startup error screen) | `Ctrl+C` | Quit immediately with code `130`; does not cancel the server run |
| Normal, no modal/Help, no active run | `Ctrl+Q` | Exit normally (code `0`); while a run is active or Help/modal is open it shows a notice instead. On the startup error screen `Ctrl+Q` exits with code `1` |
| Normal and any modal (even while submitting) | `Ctrl+X` | Cancel the active run (`POST /v1/runs/{id}/cancel`; if no `runId` yet, abort the local stream) |
| Normal | Printable characters (including `q`, Chinese/CJK), `Backspace`, `Delete`, `←`, `→`, `Home`, `End` | Edit the multiline input; `Home`/`End` move to the visual line boundaries |
| Normal | `↑` / `↓` | Move the cursor across visual lines in a multiline input; fall back to scrolling the conversation on the first/last line or in a single-line input |
| Normal | `Shift+Enter` / `Ctrl+Enter` / `Alt+Enter` / `Ctrl+J` | Insert a newline in the prompt without sending |
| Normal | `Enter` | Send the input to the selected bot (shows a notice if sending is not currently allowed) |
| Normal / sidebar overlay | `Ctrl+B` | Wide terminal: hide/show the docked right sidebar; narrow terminal: open/close the right sidebar overlay (only `Esc`, `Ctrl+B`, `Tab`/`Shift+Tab` act while the overlay is open) |
| Normal | `Tab` / `Shift+Tab` | Switch to the next/previous bot (only with no active run) |
| Normal | `Ctrl+R` / `F5` | Refresh the bot list; also resume the current run if it is a resumable interrupted run |
| Normal | `Ctrl+L` | Reload the selected bot's first history page (only with no active run; otherwise shows a notice) |
| Normal | `Ctrl+A` | Reopen a pending approval/question/external modal after closing it with `Esc` |
| Normal | `PageUp` / `PageDown`, `Ctrl+End` | Scroll the conversation (`PageUp` at the top loads older history); `Ctrl+End` jumps to the bottom and resumes following |
| Normal | `F1` | Open/close Help |
| Normal | `Esc` | Closes the sidebar overlay if open; otherwise no-op (never quits or cancels) |
| Approval modal | `↑`/`←`/`k`, `↓`/`→`/`j`, `Enter`, `Esc` | Select Allow/Reject, submit, close modal (pending remains) |
| Question modal | `↑`/`↓`/`j`/`k`, `Enter`, `Esc` | Move through options and *Custom answer…*; select/submit or enter custom input; `Esc` closes or returns from custom input |
| Unavailable modal | `Enter`, `Esc` | `Enter` repeats the external-handling notice; `Esc` closes while pending remains |
| Help | `Esc` / `F1`, `↑`/`↓`/`j`/`k`, `PageUp`/`PageDown` | Close Help; scroll Help |

Terminal resize recomputes the layout from the terminal area: the right sidebar docks only above 120 columns, margins collapse on narrow widths (2 columns normally, 1 below 44, 0 below 20), the prompt box keeps its `┃`/`╹▀` frame and shows `max(H/3, 6)` textarea rows at most, and the one-line footer plus modal/Help overlays stay inside tiny terminals without panicking. The selected bot status remains visible in the prompt meta row (and sidebar when shown) before secondary text is truncated. Chat input uses a multiline editor (`MultilineInput`) with display-width wrapping (`wrapped_lines`/`cursor_line`), UTF-8-safe cursor movement across visual lines, and a prompt height that follows the wrapped row count; the modal custom answer keeps the single-line `tui-input` editor. Bracketed paste is enabled: pasted text keeps newlines in the chat input (control characters stripped, tabs expanded) and never triggers Enter/send, while the modal's single-line custom input folds pasted newlines into spaces. Displayed server/config text is sanitized (control characters including ESC and bidi controls are removed, line endings normalized, Tab expands to spaces, oversized content truncated with a notice) and token-redacted; endpoint display strips URL userinfo, so server/config text cannot inject terminal escape sequences. `NO_COLOR` resets all foregrounds/backgrounds while keeping bold/reverse styles.

Every message (user, assistant, system and error; history and streaming) is rendered as Markdown through `tui-markdown` with syntect code highlighting: headings, bold/italic, lists, links, inline code, tables (using the conversation width) and fenced code blocks. `mermaid` fences are drawn as diagrams (flowchart, sequence, state, timeline, gitGraph, gantt) by a standalone module ported from `anomalyco/opencode`'s `packages/cli-rs/crates/mermaid` (MIT); an invalid diagram falls back to its code block and an incomplete streaming fence never panics. Styles come from the TUI's dark/light semantic palette, aligned token-for-token with opencode's `opencode` theme (page / raised.base / raised.high / raised.max, border, accent, warning/success/error), and the code theme follows it (`Base16OceanDark`/`Base16OceanLight`).

### Ghostty OSC 7501 program status

The TUI reports Ghostty OSC 7501 program status with `app=dsh-glance` (states `idle`, `working`, `blocked`, `done`, `error`; `blocked` carries `permission`/`question`/`auth`; title is the selected bot's display name or id; blocked message is the redacted pending summary; error message is the redacted failure text; `done` carries no message). No capability probe is sent and the TUI never sends `progress` or `state=clear`; on normal exit, error, or signal, `done`/`error` remain for the terminal/user, and a bot switch reports a fresh `idle` with the new title. A completed/failed state is only reported after this live round was actually observed as working; history or projected state never reports `done`/`error`, and stopped/interrupted live rounds report `idle` (a resumable interrupted round that still has a pending action reports `blocked`, matching the pending-first priority).

OSC sequences are written only when stdout is an interactive TTY and `DSH_GLANCE_PROGRAM_STATUS` is not disabled (the variable is read literally, without trimming): unset or empty → enabled (default); exact (case-insensitive) `1`, `true`, `yes`, or `on` → enabled; every other value — including `0`, `false`, `no`, `off`, or values with stray spaces — → disabled.

```sh
DSH_GLANCE_PROGRAM_STATUS=0 dsh-glance --tui   # disable OSC 7501 reporting
```

### Exit codes and terminal cleanup

| Code | Meaning |
| :--- | :--- |
| `0` | Normal exit (`Ctrl+Q` in normal mode with no modal/Help/active run) |
| `1` | Startup configuration/endpoint/token error from the full-screen error state (`Ctrl+Q`), non-TTY input/output, or terminal init/render failure |
| `2` | `--tui` usage error (not the sole first argument) |
| `130` | `Ctrl+C` or SIGINT |
| `143` | SIGTERM |
| Rust panic default | Panic; terminal restoration is best-effort |

Every exit path restores raw mode, leaves the alternate screen, and sends the cursor **Show** sequence (including initialization failure and panic-hook/Drop fallback); `Ctrl+C` in raw mode is a key event and does not cancel the server run. The terminal is restored before the background bridge is shut down, and `config.toml` is never modified.

### Limitations

- No native DSH session creation/restore or fallback to the native DSH flow; only the DS-Bot local API is used.
- No configuration hot reload; configuration and `ui.language` are read when the TUI opens (`ui.language` takes effect on reopen).
- One active run at a time; `Tab`/`Shift+Tab` and sending are blocked while it is active; cancel requires `message` scope.
- `secret`, `browser_hold`, `view`, private/local approvals, and `canRespondViaApi: false` actions must be handled in another DS Bot client; question multi-select is not supported (single option only; custom answers are validated by the server).
- No attachments/image upload, history search/edit/delete, or mouse interaction. Markdown is rendered (see above), but images are shown as text fallbacks and Mermaid support is limited to the diagram kinds listed above.
- Other bots only show active/idle from `GET /v1/bots` (`busy`/`activeTaskCount`); pending/error local states are shown for the selected bot only.
- 429 responses show a "retry later" message without a delay (the API client does not carry `Retry-After`); a cancelled stream with no `runId` only aborts locally; non-resumable interruptions clear the active run, while resumable ones keep it for `Ctrl+R`.
- The TUI does not test against a real bot automatically (no message or approval is sent by tests); see [SPEC §4.10](SPEC.md) and [CONFIGURATION](CONFIGURATION.md) for the full contract.

## CLI Reference

Repeated invocations route over `GApplication` IPC to the running instance:

```sh
dsh-glance                      # Start background daemon and show desktop companion
dsh-glance --open-main          # Open or focus the main window
dsh-glance --open-session <ID>  # Open main window and jump to a specific session
dsh-glance --toggle-prompt      # Toggle the Quick Prompt panel (great for keybindings)
dsh-glance --status             # Print connection, main window, and companion diagnostics
dsh-glance --quit               # Quit the running daemon gracefully
```

Debug flags via `DSH_GLANCE_DEBUG` (comma-separated):
- `1` or `true`: enables `log,console,heartbeat`
- `log`: defaults `RUST_LOG` to `debug`
- `console`: forwards WebView `console` messages to stdout
- `heartbeat`: logs main-window state every 2 seconds while visible
- `wayland`, `gdk`: enables `WAYLAND_DEBUG=client` or `GDK_DEBUG=events,frames`
- `eval`: enables `dsh-glance --eval <SCRIPT>` (executes JS inside the authenticated DSH page; disabled unless explicitly enabled)

## Wayland & niri Integration

`dsh-glance` does not modify your compositor configuration and applies window blur natively without compositor rules. Optional niri bindings in `~/.config/niri/config.kdl`:

```kdl
binds {
    Mod+Shift+P { spawn "dsh-glance" "--toggle-prompt"; }
    Mod+Shift+G { spawn "dsh-glance" "--open-main"; }
}
```

If you want the desktop pet (`namespace = "dsh-glance-pet"`, default layer `overlay`) placed within the backdrop instead of above fullscreen apps, either set `pet.layer = "top"` in `config.toml` or add a niri layer rule:

```kdl
layer-rule {
    match namespace="^dsh-glance-pet$"
    place-within-backdrop true
}
```

### Terminal UI

`dsh-glance --tui` uses the DS-Bot local API rather than the native DSH bridge; its scope, read-only configuration, history semantics, keys, exit codes and terminal/OSC behavior are documented in [Terminal UI (`--tui`)](#terminal-ui---tui). It cannot answer `secret`, `browser_hold`, `view`, privacy/local approvals or `canRespondViaApi: false` actions, and it does not restore a DSH native session.

## Known Scope & Limitations

- **Single primary output**: Floating companion coordinates are clamped to the first monitor reported by GDK at startup; multi-monitor spanning is not implemented.
- **Fullscreen direct scanout**: When an active workspace has a window filling the entire output, compositors like niri use direct scanout and throttle `Top`-layer surfaces underneath it.
- **Wayland IME & focus**: Quick Prompt uses `KeyboardMode::OnDemand`; real-world IME composition depends on compositor focus behavior.
- **Desktop entry icon**: No icon asset is bundled; launchers display a fallback icon unless you provide one.
- **Env var overrides**: `DSH_URL` and `DSH_HOME` overrides take effect at runtime without being shown in the DSH web settings UI.
- **Tray watcher restarts**: The tray icon registers with `org.kde.StatusNotifierWatcher` at startup; if your shell/bar restarts later, restart `dsh-glance` to re-register.

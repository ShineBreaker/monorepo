# User Guide

This guide covers installation, first-run onboarding, DSH authentication, daily desktop companion controls, the terminal UI (`--tui`), CLI commands, and Wayland compositor integration.

## Installation

Prerequisites for running the app:

- A Wayland compositor supporting `wlr-layer-shell` (verified on **niri**)
- A local [DeepSeek Harness](https://github.com/deepseek-ai) (`dsh web`) installation

### Release packages (Linux x86_64)

Download the artifacts from [GitHub Releases](https://github.com/ShineBreaker/monorepo/releases) and verify `sha256sum -c SHA256SUMS` first. See [Release & Versioning](RELEASE.md) for the supported systems and artifact details.

```sh
sudo apt install ./bot-glance_<version>_amd64.deb          # Ubuntu 26.04+
sudo dnf install ./bot-glance-<version>-1.x86_64.rpm       # Fedora 44+
chmod +x bot-glance-<version>-x86_64.AppImage && ./bot-glance-<version>-x86_64.AppImage
```

### GNU Guix

Requires [GNU Guix](https://guix.gnu.org/) with `cargo-inputs-from-lockfile` support. Build or install using `just` (see [Development Guide](DEVELOPMENT.md) for development builds):

```sh
just app-build          # Build release binary to target/release/bot-glance
just pkg-build          # Build Guix package via modules/monorepo/packages/bot-glance.scm and print $out
just pkg-install        # Install into your active Guix profile (~/.guix-profile)
```

The Guix package installs `$out/bin/bot-glance` (wrapped with GTK, WebKit, locale, GStreamer, and gdk-pixbuf environment paths), `$out/share/applications/bot-glance.desktop` (`Exec` launches `--open-main`), `$out/share/bot-glance/plugin/` (pure-JS DSH settings plugin), and `$out/share/bot-glance/dsbot-plugin/` (pure-JS DS Bot adapter plugin).

### Build from source

On other modern Linux distributions (Ubuntu 26.04, Fedora 43/44, and similar stacks with GTK 4.20+ and GStreamer 1.26+), install the dependencies listed in [docs/RELEASE.md](RELEASE.md) and run `just app-build` (or `cargo build --release --locked`). No Guix is required. `just pkg-deb`, `just pkg-rpm`, and `just pkg-appimage` build packages from the release binary on their target systems.

Packaged binaries run directly in a normal shell without `guix shell`. To give your launcher a custom icon, place an icon under `share/icons/hicolor/...` and add `Icon=` to the desktop entry.

## First-Run Onboarding

On first launch (before onboarding is completed), `bot-glance` opens the main window directly to a 5-step setup wizard—even if `main_window.open_on_startup = false`:

1. **Welcome**: Introduces the desktop companion and main workspace window.
2. **Plugins & Assets**: Auto-detects status and lets you toggle:
   - **bot-glance settings plugin**: Adds the *Desktop Companion* settings panel in DSH and auto-syncs `dsh web` login credentials on startup (`dsh plugin --profile web add ...`). If broken local bundle links block installation, a cleanup action removes them first.
   - **bot-glance DS Bot adapter plugin**: Keeps the current page visible behind DS Bot's settings search and makes its full settings sheet fill the `bot-glance` window.
   - **DS Bot (recommended)**: Installs the DSH 0.4-compatible `ds-bot` alpha build (`0.4.16-alpha.11`) with theme and UI adaptation included.
   - **Pet assets**: Downloads `dsh-pet` v0.4.14 artwork directly from npm (via jsDelivr) into `${XDG_DATA_HOME:-~/.local/share}/bot-glance/pet-assets` without installing the `dsh-pet` web plugin (so you won't get a duplicate pet inside the web UI). Once downloaded, the native desktop pet activates automatically.
3. **Connect to DSH**: If the settings plugin is installed, restarting `dsh web` automatically syncs the startup line; click **Check again** to retry, or expand **Paste startup line manually** to paste `dsh web: http://…/?token=…` or the URL directly.
4. **Controls**: Quick overview of badge/pet gestures, system tray, shortcuts, and settings.
5. **Finish**: Opens DSH immediately if connected, or lands on the standalone connection page waiting for credentials.

One-time UI state (`onboarding_completed` and `widget_hint_shown`) is stored separately in `${XDG_CONFIG_HOME:-~/.config}/bot-glance/ui-state` so `config.toml` stays clean.

## Authentication & Login Flow

`dsh web` generates an ephemeral launch token on startup and prints a startup line (`dsh web: http://127.0.0.1:3080/?token=…`). `bot-glance` authenticates like another browser:

1. **Automatic sync (DSH 0.3.0+ with plugin)**: When `dsh web` starts, the installed `bot-glance` plugin listens to `webserver/entry-url` and atomically writes the launch URL to `${XDG_CONFIG_HOME:-~/.config}/bot-glance/launch-url` (`0600`).
2. **Manual paste (without plugin or on DSH 0.2.2)**: Paste the startup line into the connection screen, or write it to `${XDG_CONFIG_HOME:-~/.config}/bot-glance/launch-url` (`0600`).
3. **Persistent session**: `bot-glance` exchanges the launch URL once (`GET` without following redirects) and stores the signed DSH session cookie (`0600`) in `${XDG_CONFIG_HOME:-~/.config}/bot-glance/session`. This cookie remains valid across `dsh web` restarts.

If credentials are missing, unreadable, or rejected (`401`), the main window transitions straight to the connection screen instead of wasting retries, and automatically reconnects as soon as `launch-url` or `session` appears or updates on disk.

Security boundaries:
- Never reads `$DSH_HOME/.credentials.yaml` or scrapes `dsh web` logs/stdout.
- Masks tokens in all log output and `--status` reports.
- `DSH_URL` overrides `dsh.url`; `DSH_HOME` overrides `dsh.home` (default `~/.dsh`).

## Desktop Companion & Controls

`bot-glance` runs as a single background instance (`org.botglance.App`) with a native `gtk4-layer-shell` companion—either a minimal translucent floating badge or an animated native desktop pet when pet assets are present.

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
- **System tray**: Exposes a `StatusNotifierItem` + `DBusMenu` icon (`bot-glance`). Left-click opens the main window; right-click offers *Open main window*, *Quick prompt*, *Reconnect*, and *Quit bot-glance*.
- **Colors & theme**: In the DSH WebUI settings panel, *Desktop Companion → Advanced → Colors & theme* offers a palette (`default`, `nord`, `solarized`, `gruvbox`, `onedark`, `github`, `custom`) and a 16-color custom JSON array (used when the palette is `custom`). Saving applies the palette to the DSH main UI immediately, without reload. The native GTK surfaces (badge / pet / status pages) keep the system theme and do not follow these colors in this release, so the three surfaces are not guaranteed to match exactly. Transparent-background tinting follows the palette on the next theme change; a restart is required for the window-level transparency setup itself.

## Terminal UI (`--tui`)

`bot-glance --tui [DIR]` opens a Rust terminal UI in the current terminal. It is the same binary as the desktop companion, but starts before any GTK/WebKit initialization: it needs no `DISPLAY` or `WAYLAND_DISPLAY`, does not register the GTK single-instance application, and can run alongside the desktop daemon (and alongside other `--tui` sessions).

The TUI has two modes in one shell:

- **Workspace mode (default)** connects to the local `dsh web` through the native DSH client, uses the current directory (or `DIR`) as the workspace, and opens directly into an opencode-style conversation home. It supports native session creation, session restoration from the sidebar/picker, basic model selection, workspace/session grouping (including **Unclassified** for directories that were declined or never added), approvals/questions, and mouse input.
- **Bot mode** uses the DS-Bot local API and needs neither the DSH WebUI nor the main window. Switch with `Ctrl+T`, the clickable two-segment Chat/Bot toggle at the bottom-left of the home screen, or the clickable mode chip in the footer of session/Bot views.

Workspace mode reads the same DSH login credentials/launch URL as the desktop app and never writes a new session cookie back to disk. Bot mode uses the same DS-Bot endpoint/token discovery as before. If `config.toml` is missing, the TUI does **not** create or write it; it falls back to environment variables and candidate DSH homes. A DS-Bot binding failure does not prevent workspace mode from starting; Bot mode shows a localized configuration-error page with a clickable mode chip to return to workspace mode.

### Prerequisites and startup

1. **Workspace mode**: have a locally running `dsh web` with valid saved DSH credentials (or a recent launch URL). Open the TUI in the project directory you want to use: `bot-glance --tui` uses the current directory without prompting; `bot-glance --tui /path/to/project` expands `~`/relative paths, checks that the directory exists, and asks whether to add it as a workspace when it is not already registered.
2. **Bot mode** (optional): enable the DS-Bot local API in DS Bot under **Settings → Connection → API**, create a token with `read` / `message` / `approval` scopes as needed, and provide `pet.ds_bot_endpoint`/`pet.ds_bot_token` in `config.toml`, `DS_BOT_API_ENDPOINT`/`DS_BOT_API_TOKEN`, or the candidate DSH home `bot/api-endpoint.json`. See [CONFIGURATION](CONFIGURATION.md).
3. Configuration and `ui.language` are read once when the TUI opens; there is no configuration hot reload. Reopen the TUI after editing configuration or language.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY bot-glance --tui
env -u DISPLAY -u WAYLAND_DISPLAY bot-glance --tui ~/Projects/demo
```

- stdin and stdout must both be an interactive TTY; otherwise it prints a localized error and exits `1` (no raw mode, no OSC sequences).
- `--tui` must be the first argument. It accepts no argument or one directory argument. Extra arguments (`--tui --open-main`, repeated `--tui`, …), an empty/option-like directory, or a missing/non-directory path print a localized error and exit `2` before entering raw mode. Existing calls whose first argument is not `--tui` keep the old behavior (`--open-session --tui` still treats `--tui` as a session id).

### Screen and workflow

**Workspace mode**

- The initial screen follows opencode's home layout: no top bar, 75-column centered prompt box, footer with current directory and key hints, and a one-row bottom margin. Its logo is bot-glance's own six-line ASCII-art wordmark (not opencode's logo), rendered in the accent color. At the bottom-left sits a clickable two-segment `Chat / Bot` mode switch (active segment bold/accent), mirroring the version number at the bottom-right on the same row (both inset two columns). The conversation view mirrors opencode's session layout (user blocks, assistant Markdown, model metadata in the prompt, footer). A fixed status row directly above the prompt shows the current model/bot and "Generating…" while a run is active, or slash-command suggestions while the prompt begins with `/`; new content follows to the latest line once the transcript is at the bottom.
- **Collapsed transcript (default)**: system prompts, injected context (`runtime-context`, `skill-catalog`, `time-context`, …), reasoning/thinking, tool calls, and tool results are folded into single-line, low-contrast rows (`▸` + muted label + faint details) and tightly grouped without blank lines; only user prompts, agent replies, and code-edit diff cards are shown expanded by default. Code edits show at most five diff lines in the collapsed preview (with `+added/-removed` counts); human user messages remain normal raised blocks, and synthetic context injections never masquerade as user messages. Click any folded row or code-edit card to expand (chevron `▾`, indented full details; code edits show the complete diff) and click again to collapse.
- On terminals wider than 120 columns a 42-column right sidebar is docked. On narrow terminals it is hidden by default; `Ctrl+B` opens/closes a 42-column overlay with a dimmed scrim. The sidebar has **New session**, workspace groups with their sessions, an **Unclassified** group, and connection/directory information at the bottom. Click a workspace to activate it, click a session to restore it, or click **New session** to clear the current conversation and return to home.
- On startup the background bridge calls `models/catalog` and `session/list`, then subscribes to `/api/remote.mux` (`$events`, `workspace/follow`, and `session/follow` for the current session). Session follow snapshots/events/assistant streams rebuild the timeline; failures appear as an error entry, never as fake success. `F5`/`Ctrl+R` refreshes or retries a failed connection.
- Submitting from home creates a session (`session/create`, preferring the active workspace ID, otherwise `cwd`), applies the selected model if any (`session/selectModel`), then sends `session/prompt` (`mode: queue`). With an existing session it prompts that session. `Ctrl+X` calls `session/cancel`; `PageUp`/`PageDown` scroll and `session/page` loads older messages when available. Reaching the bottom again restores auto-follow so new streamed rows stay visible.
- **Slash commands**: entering `/resume` opens the session picker to pick and restore a session; `/new`, `/model`, `/open [DIR]`, `/help`, and `/quit` are local commands. Once a session is active, typing `/` lazily loads DSH command descriptors (`commands/list`); known commands run through `commands/execute` and show the result. Unknown `/...` input (including absolute paths) stays a normal prompt, and command hints appear in the fixed line above the prompt.
- **Directory and workspace classification**: `--tui DIR` (or opening a directory with `Ctrl+O`/the sidebar button) asks whether to add a directory that is not yet a registered workspace. **Yes** calls `workspace/create` and activates it; **No** leaves the session under **Unclassified**. Starting with no `DIR` goes straight to the opencode home without a modal, to keep the initial screen identical; sessions whose directory is not a registered workspace appear under **Unclassified**. The directory modal resolves relative input against the active directory and validates that it exists.
- **Model picker**: `Ctrl+G` or the model button opens choices from `models/catalog`; selecting on an existing session calls `session/selectModel`, while on home it sets the model for the next created session. **Session picker**: `Ctrl+S` opens **New session** plus recent sessions; restoring one rebuilds its timeline via `session/follow`.
- **Approvals and questions**: `$events` waterfall requests `approval/request` and `user-questions/request` open modals. Answers go back through `$events/result` with the captured `clientId`/`eventId`: approvals send `allowed-once` or `rejected`; questions send `{answers:[{id,selected,custom}]}`. `y`/`n`/`Esc`, arrows/`Tab`/`h`/`l`/`Enter`, and mouse clicks all work on approvals; questions support single-choice selection plus a custom-answer input.

| Context | Keys | Action |
| :--- | :--- | :--- |
| Workspace/Bot switch | `Ctrl+T`, or click the bottom-left `Chat / Bot` toggle on home | Toggle Workspace (native DSH) and Bot (DS-Bot API) modes; in session/Bot views the footer mode chip is also clickable |
| Prompt | `Enter` | Send (creates session on home) |
| Prompt | `Shift+Enter`, `Ctrl+Enter`, `Alt+Enter`, `Ctrl+J` | Insert a newline without sending |
| Prompt / conversation | `↑` / `↓` | Move across visual input lines; fall back to scrolling the conversation on the first/last line |
| Conversation | `PageUp`, `PageDown`, `Ctrl+End` | Scroll / load older page; jump to bottom and resume follow |
| Workspace | `Ctrl+N` | New session (returns to home) |
| Workspace | `Ctrl+S` | Session picker / restore a previous session |
| Workspace | `Ctrl+G` | Model picker |
| Workspace | `Ctrl+O` or sidebar button | Open directory modal |
| Workspace | `Ctrl+B` | Toggle the docked right sidebar (wide) or right sidebar overlay (narrow) |
| Workspace | `Ctrl+X` | Cancel the active run (`session/cancel`) |
| Workspace | `Ctrl+L` | Reload current session follow |
| Workspace | `Ctrl+R` / `F5` | Refresh catalog/sessions, or retry a failed/connecting DSH connection |
| Workspace/Bot | `F1`, `Esc` | Open/close Help; close sidebar overlay/help/cancelable modal |
| Any state | `Ctrl+C` | With an active generation, stop it on the first press; press again (or when idle) to quit with code `130` |
| Any state | `Ctrl+V`, middle click | Paste clipboard text or file paths; clipboard images are saved to a temporary file and their path is inserted |
| Any state | `Ctrl+Q` | Quit with code `0` in normal idle state; blocked with a notice while a run/modal is active (Bot config-error page exits `1`) |
| Add-workspace modal | `←`/`→`/`Tab`/`Shift+Tab`/`h`/`l`, `y`/`n`, `Esc`, `Enter` | Choose Yes/No, confirm the highlighted choice, or close |
| Approval modal | `←`/`→`/`Tab`/`h`/`l`, `y`/`n`/`Esc`, `Enter` | Select Allow/Reject, answer, or dismiss |
| Question modal | `↑`/`↓`/`j`/`k`, `Enter` | Move across options/custom answer and submit |
| Model/session picker | `↑`/`↓`/`j`/`k`, `Enter`, `Esc` | Choose an item or close |
| Directory modal | Text, `Enter`, `Esc` | Edit path, submit, or close |

The TUI requests kitty keyboard-protocol disambiguation on entry so supporting terminals (for example Ghostty or kitty) deliver `Shift+Enter`, `Ctrl+Enter`, and `Ctrl+T`/`Ctrl+M` as distinct key events; terminals that ignore it can use `Ctrl+J` or `Alt+Enter` for newlines and `Ctrl+T` for mode switching. `Ctrl+M` is only distinguishable from `Enter` when the terminal reports them separately.

**Mouse**: mouse capture is enabled on entry. The wheel scrolls the conversation, sidebar, Help, and model/session picker lists. A left click works on sidebar workspaces/sessions/New session, the bottom-left `Chat / Bot` toggle on home, the footer mode chip in session/Bot views, collapsed transcript rows and code-edit cards (click to toggle expand/collapse), the prompt model button, prompt text placement (mapping visual lines and columns to the multiline cursor), modal choices/buttons, the narrow-sidebar scrim, overlay/Help backdrops, and middle-click paste. Drag, double-click, right-click menus, and terminal file drag-and-drop are not supported.

**Bot mode**

- Bot mode keeps the opencode-style chat surface (no top bar) **and restores the left-side bot sidebar from the earlier TUI**: terminals at least 48 columns wide dock a left sidebar whose width is 16/20/24 columns for 48–59/60–71/72+ columns (two-line bot entries, selected row highlight, selected bot name/status at the top, connection state/endpoint at the bottom); narrower terminals hide it. `Ctrl+B` shows/hides the Bot sidebar. On entry the bridge checks `GET /v1/health` and `GET /v1/bots` (transient network/429/5xx errors retry up to 3 times with 1/2/4 s delays; 401/403/400/404/409 fail immediately); selecting a bot loads history from `GET /v1/bots/{id}/messages?limit=200`. History is DS-Bot's long-lived bot conversation history, not a native DSH session.
- Type a message and press `Enter` to send; streaming, cancel, resume, history pagination, and approval/question handling use the DS-Bot API as documented below. The selected bot's sidebar row and footer mode chip are clickable; the prompt metadata shows the selected bot/status.
- Bot-mode keys: `Tab`/`Shift+Tab` switch bot; `Ctrl+X` cancel run (any modal, including while submitting); `Ctrl+R`/`F5` refresh bots and resume a resumable interrupted run; `Ctrl+L` reload history; `Ctrl+A` reopen a pending modal after closing it; `Ctrl+B` show/hide the left bot sidebar; `F1` Help; `Esc` closes a modal/Help/sidebar overlay but never quits. Approval modal: `↑`/`←`/`k` Allow, `↓`/`→`/`j` Reject, `Enter` submit, `Esc` close (pending remains). Question modal: `↑`/`↓`/`j`/`k` options and *Custom answer…*, `Enter` select/submit, `Esc` close/back. Unavailable actions (`secret`, `browser_hold`, `view`, privacy/local approvals, `canRespondViaApi: false`) cannot be answered via API and must be handled in another DS Bot client. While a run is active, switching bots and sending another message are blocked; cancel requires `message` scope. API errors are shown locally with a localized title, redacted detail, and guidance (401/403/400/404/409/429).

### Ghostty OSC 7501 program status

The TUI reports Ghostty OSC 7501 program status with `app=bot-glance` (states `idle`, `working`, `blocked`, `done`, `error`; `blocked` carries `permission`/`question`/`auth`; title is the selected/current display name or id; blocked message is the redacted pending summary; error message is the redacted failure text; `done` carries no message). No capability probe is sent and the TUI never sends `progress` or `state=clear`; on normal exit, error, or signal, `done`/`error` remain for the terminal/user. A completed/failed state is only reported after this live round was actually observed as working; history or projected state never reports `done`/`error`, and stopped/interrupted live rounds report `idle`.

OSC sequences are written only when stdout is an interactive TTY and `BOT_GLANCE_PROGRAM_STATUS` is not disabled (the variable is read literally, without trimming): unset or empty → enabled (default); exact (case-insensitive) `1`, `true`, `yes`, or `on` → enabled; every other value — including `0`, `false`, `no`, `off`, or values with stray spaces — → disabled.

```sh
BOT_GLANCE_PROGRAM_STATUS=0 bot-glance --tui   # disable OSC 7501 reporting
```

### Exit codes and terminal cleanup

| Code | Meaning |
| :--- | :--- |
| `0` | Normal exit (`Ctrl+Q` in normal idle state with no modal/Help/active run) |
| `1` | Startup configuration failure from the full-screen error state (`Ctrl+Q`), non-TTY input/output, or terminal init/render failure |
| `2` | `--tui` usage or directory error (extra/duplicate/invalid arguments or non-directory path) |
| `130` | `Ctrl+C` or SIGINT |
| `143` | SIGTERM |
| Rust panic default | Panic; terminal restoration is best-effort |

Every exit path restores raw mode, disables bracketed paste and mouse capture, pops keyboard-protocol enhancement flags, leaves the alternate screen, and sends the cursor **Show** sequence (including initialization failure and panic-hook/Drop fallback); in raw mode `Ctrl+C` is a key event that stops an active generation on the first press and exits `130` on the second (or immediately when idle). The terminal is restored before background bridges are shut down, and `config.toml`/DSH credentials are never modified.

### Limitations

- Workspace mode follows opencode's home/conversation shell, not every opencode route or feature: no attachments/images or file upload/drag-and-drop (clipboard images and file paths are inserted as text paths only), no interactive command completion/argument hints (local slash commands and DSH command execution are supported), custom agents/permission profiles, session rename/delete/search, multi-select questions, right-click/double-click/drag, terminal file drop, or custom themes. Approvals/questions only cover `approval/request` and `user-questions/request`; custom model IDs cannot be entered.
- Bot mode has no native DSH session creation/restore or fallback to workspace mode; only the DS-Bot local API is used. No attachments/image upload, history search/edit/delete, or Mermaid diagrams outside the six supported kinds; images render as text fallbacks. Multi-select questions are single-option only (custom answers are validated by the server); `secret`, `browser_hold`, `view`, private/local approvals, and `canRespondViaApi: false` actions must be handled elsewhere. Other bots only show active/idle from `GET /v1/bots`; pending/error local states apply to the selected bot. 429 responses show a "retry later" message without a delay; a cancelled stream with no `runId` only aborts locally; non-resumable interruptions clear the active run, while resumable ones keep it for `Ctrl+R`.
- No configuration hot reload; configuration and `ui.language` are read when the TUI opens. Mouse support is limited to terminal SGR events (no system drag/inertia). Real message/approval traffic is not sent automatically by tests; see [SPEC §4.10](SPEC.md) and [CONFIGURATION](CONFIGURATION.md) for the full contract.

## CLI Reference

Repeated invocations route over `GApplication` IPC to the running instance:

```sh
bot-glance                      # Start background daemon and show desktop companion
bot-glance --open-main          # Open or focus the main window
bot-glance --open-session <ID>  # Open main window and jump to a specific session
bot-glance --toggle-prompt      # Toggle the Quick Prompt panel (great for keybindings)
bot-glance --status             # Print connection, main window, and companion diagnostics
bot-glance --quit               # Quit the running daemon gracefully
```

By default only `warning` and above is logged (timestamps, level and module target included).
Debug flags via `BOT_GLANCE_DEBUG` (comma-separated):
- `1` or `true`: enables `log,console,heartbeat`
- `log`: defaults `RUST_LOG` to `debug`, records recent log lines and writes a crash report to
  `~/.local/state/bot-glance/crash-*.log` when the WebKit page process dies (reason, URI, window
  state, environment and recent log ring buffer)
- `console`: forwards WebView `console` messages, uncaught exceptions and unhandled rejections to the log
  (and lets the injected menu script emit placement traces)
- `heartbeat`: logs main-window state every 2 seconds while visible
- `wayland`, `gdk`: enables `WAYLAND_DEBUG=client` or `GDK_DEBUG=events,frames`
- `eval`: enables `bot-glance --eval <SCRIPT>` (executes JS inside the authenticated DSH page; disabled unless explicitly enabled)

From the project directory, `just run --debug` builds the debug binary, stops the running instance
and starts it with `BOT_GLANCE_DEBUG=1 --open-main`.

## Wayland & niri Integration

`bot-glance` does not modify your compositor configuration and applies window blur natively without compositor rules. Optional niri bindings in `~/.config/niri/config.kdl`:

```kdl
binds {
    Mod+Shift+P { spawn "bot-glance" "--toggle-prompt"; }
    Mod+Shift+G { spawn "bot-glance" "--open-main"; }
}
```

If you want the desktop pet (`namespace = "bot-glance-pet"`, default layer `overlay`) placed within the backdrop instead of above fullscreen apps, either set `pet.layer = "top"` in `config.toml` or add a niri layer rule:

```kdl
layer-rule {
    match namespace="^bot-glance-pet$"
    place-within-backdrop true
}
```

### Terminal UI

`bot-glance --tui [DIR]` defaults to workspace mode over the native DSH bridge (opencode-layout home/conversation with its own ASCII-art logo, current directory as workspace, native sessions/models, approvals/questions, mouse), and can switch with `Ctrl+T` or the bottom-left `Chat / Bot` toggle (or footer mode chip) to Bot mode over the DS-Bot local API. Its scope, read-only configuration, keys, exit codes and terminal/OSC behavior are documented in [Terminal UI (`--tui`)](#terminal-ui---tui). Workspace mode cannot answer non-`approval/request`/`user-questions/request` waterfalls; Bot mode cannot answer `secret`, `browser_hold`, `view`, privacy/local approvals or `canRespondViaApi: false` actions.

## Known Scope & Limitations

- **Single primary output**: Floating companion coordinates are clamped to the first monitor reported by GDK at startup; multi-monitor spanning is not implemented.
- **Fullscreen direct scanout**: When an active workspace has a window filling the entire output, compositors like niri use direct scanout and throttle `Top`-layer surfaces underneath it.
- **Wayland IME & focus**: Quick Prompt uses `KeyboardMode::OnDemand`; real-world IME composition depends on compositor focus behavior.
- **Desktop entry icon**: No icon asset is bundled; launchers display a fallback icon unless you provide one.
- **Env var overrides**: `DSH_URL` and `DSH_HOME` overrides take effect at runtime without being shown in the DSH web settings UI.
- **Tray watcher restarts**: The tray icon registers with `org.kde.StatusNotifierWatcher` at startup; if your shell/bar restarts later, restart `bot-glance` to re-register.

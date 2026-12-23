<div align="center">

<img src="assets/dsh-glance.svg" alt="dsh-glance icon" width="128" height="128" />

# dsh-glance

**A featherweight native Wayland companion & on-demand frosted-glass workspace for [DeepSeek Harness](https://github.com/deepseek-ai).**

Always one click away on your desktop. Zero browser bloat when idle.

<p>
  <a href="README.md"><strong>English</strong></a> ·
  <a href="README.zh-CN.md">简体中文</a>
</p>

![Rust & GTK4](https://img.shields.io/badge/GTK4-Rust-orange?style=flat-square&logo=rust)
![Wayland Layer-Shell](https://img.shields.io/badge/Wayland-Layer--Shell-blue?style=flat-square)
![Built with Guix](https://img.shields.io/badge/Built%20with-GNU%20Guix-yellow?style=flat-square)
![Bilingual UI](https://img.shields.io/badge/UI-English%20%7C%20%E7%AE%80%E4%BD%93%E4%B8%AD%E6%96%87-teal?style=flat-square)
![License: MITNC-1.0](https://img.shields.io/badge/License-MITNC--1.0-red?style=flat-square)

</div>

---

## Why `dsh-glance`?

Keeping a full browser window open all day just to check on your local `dsh web` agent burns hundreds of megabytes of RAM and clutters your tiling workspace.

**`dsh-glance` flips the model:**

- **20–40 MB always-on presence** — Lives on your desktop as a minimal translucent badge (or an animated native desktop pet) with zero WebKit overhead.
- **Instant Quick Prompt from anywhere** — Click your companion or hit a global shortcut to fire off a prompt—or drop files straight onto it—without ever opening the main window.
- **Full DSH WebUI on demand, auto-freed when idle** — Opens a frosted-glass WebKit6 window whenever you need the full workspace, hides it on close, and automatically tears down WebKit processes after 10 minutes of idle time.

---

## Highlights

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>🪶 Featherweight Companion</h3>
      <p>
        Built natively with <strong>GTK4 + gtk4-layer-shell</strong>. Shows live connection and session state at a glance (idle, working, needs input, error, done) and pops up compact native toasts when an agent needs you—click any toast to jump straight to that session.
      </p>
    </td>
    <td width="50%" valign="top">
      <h3>🐾 Native Desktop Pet</h3>
      <p>
        Have <a href="https://github.com/PC2005-cloud/dsh-pet">dsh-pet</a> artwork? Your floating badge automatically transforms into a <strong>GStreamer VP9-alpha</strong> native desktop pet with physics-based drag &amp; throw, sleep mode, click reactions, multi-pet support, and live work-status speech bubbles.
      </p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>⚡ Quick Prompt &amp; File Drop</h3>
      <p>
        Short-click the badge/pet (or bind <code>dsh-glance --toggle-prompt</code> to a compositor key) for an instant native prompt bar. Drag local files directly onto the companion to attach their paths and start a new session in that directory.
      </p>
    </td>
    <td width="50%" valign="top">
      <h3>🪟 Frosted-Glass Main Window</h3>
      <p>
        Lazy-loaded <strong>WebKit6</strong> window with native Wayland background blur, light/dark theme synchronization, and translucent DSH shell styling. Closing hides it in the background; idle auto-destroy reclaims WebKit memory automatically.
      </p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>🧩 Native DSH Settings Integration</h3>
      <p>
        Includes a zero-dependency <strong>DSH plugin</strong> that adds a <em>Desktop Companion</em> page right inside DSH Settings—complete with a live blur preview, pet picker, 1-click asset downloader, hot-reload config, and automatic login sync on DSH 0.3.0+.
      </p>
    </td>
    <td width="50%" valign="top">
      <h3>🔔 System Tray &amp; Bilingual UI</h3>
      <p>
        Registers a native <code>StatusNotifierItem</code> tray icon for quick access, and ships with polished <strong>English</strong> and <strong>简体中文</strong> interfaces across both the native app and DSH settings UI.
      </p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>⌨️ Terminal UI (<code>--tui</code>)</h3>
      <p>
        A lightweight Rust <strong>ratatui</strong> terminal chat backed by the DS-Bot local API, with an opencode-aligned chat surface (right sidebar, multiline prompt box, raised user message blocks, styled footer hints) plus streaming replies, paged bot history, approvals/questions, and run cancel/resume — without opening the WebUI or initializing GTK/WebKit. Runs alongside the desktop daemon via <code>dsh-glance --tui</code>.
      </p>
    </td>
    <td width="50%" valign="top">
      <h3>📟 Ghostty OSC 7501 Status</h3>
      <p>
        Reports terminal program status (<code>idle</code> / <code>working</code> / <code>blocked</code> / <code>done</code> / <code>error</code>) as <code>app=dsh-glance</code> over OSC 7501 when stdout is a TTY. Disable with <code>DSH_GLANCE_PROGRAM_STATUS=0</code>; no capability probe and no <code>state=clear</code> on exit.
      </p>
    </td>
  </tr>
</table>

---

## Quick Start

### 1. Install or Build

Prebuilt release assets (`.deb`, `.rpm`, `.AppImage`) and source archives are published on [GitHub Releases](https://github.com/ShineBreaker/monorepo/releases). Verify `sha256sum -c SHA256SUMS` before installing; target systems and package details are in [Release & Versioning](../../../docs/dsh-glance/RELEASE.md).

Or build from source with [GNU Guix](https://guix.gnu.org/) (or a modern Linux distribution toolchain; see [Development & Verification](../../../docs/dsh-glance/DEVELOPMENT.md)):

```sh
just pkg-install        # Build & install into your active Guix profile (~/.guix-profile)
# Or build locally:
just app-build          # Compiles release binary to target/release/dsh-glance
```

### 2. Launch & Guided Setup

Run `dsh-glance` (or launch it from your app menu):

```sh
dsh-glance
```

On first launch, a **5-step setup wizard** walks you through everything automatically:
1. Installs the **dsh-glance settings plugin** into your DSH `web` profile (with automatic login sync on DSH 0.3.0+).
2. Optionally downloads **desktop pet assets** (`dsh-pet` v0.4.14) directly—no duplicate web-page pet needed.
3. Connects to `dsh web` (automatically via the plugin, or by pasting the startup line once).

### 3. Add a Wayland Keybinding (Optional, niri example)

```kdl
binds {
    Mod+Shift+P { spawn "dsh-glance" "--toggle-prompt"; }
    Mod+Shift+G { spawn "dsh-glance" "--open-main"; }
}
```

---

## Essential Commands

```sh
dsh-glance                      # Start background daemon & desktop companion
dsh-glance --open-main          # Open or focus the main workspace window
dsh-glance --open-session <ID>  # Open main window directly to a session
dsh-glance --toggle-prompt      # Toggle the Quick Prompt panel
dsh-glance --status             # Print connection, window, and companion status
dsh-glance --quit               # Quit gracefully
dsh-glance --tui                # Open the terminal UI (DS-Bot local API; interactive TTY required)
```

---

## Terminal UI (`--tui`)

`dsh-glance --tui` starts the same binary as a foreground terminal UI. It runs before GTK/WebKit initialization, needs no `DISPLAY`/`WAYLAND_DISPLAY`, does not use the daemon's single-instance IPC, and can run alongside the desktop daemon and other TUI sessions. It talks to the **DS-Bot local API**, so you do not need to open the WebUI.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY dsh-glance --tui
```

Prerequisites and setup:

- Enable the DS-Bot local API (off by default) in DS Bot **Settings → Connection → API** and create an access token. Scopes: `read` for the bot list, history, run lookup, and stream resume; `message` for sending, cancelling, and question answers; `approval` (high-risk) additionally for answering tool approvals.
- Endpoint and token use the existing fields `pet.ds_bot_endpoint` / `pet.ds_bot_token`, `DS_BOT_API_ENDPOINT` / the token environment variable, or `bot/api-endpoint.json` under a candidate DSH home (`dsh.home`, `DSH_HOME`, `~/.local/share/dsh`, `~/.dsh`, `~/.ds-bot`). Endpoints must be loopback `http://` (`127.0.0.1`, `localhost`, `[::1]`). `pet.ds_bot_enabled` is **not** required for the TUI (it only binds the desktop pet's quick prompts); `pet.ds_bot_id` is the preferred bot.
- TUI configuration is **read-only**: a missing `config.toml` is not created or written; the TUI falls back to environment variables and candidate DSH homes with a non-blocking notice. Invalid config, missing/invalid endpoint, or missing token shows a localized full-screen error with guidance and never falls back to a native DSH session. Token values are never displayed in the UI, logs, or OSC output.
- stdin and stdout must be an interactive TTY; `--tui` must be the first and only argument (extra arguments exit `2`; non-TTY exits `1`; normal exit `0`, startup/terminal error `1`, Ctrl-C/SIGINT `130`, SIGTERM `143`; terminal restore includes the cursor **Show** sequence, and panic restore is best-effort).

What it supports:

- opencode-aligned chat surface in a lightweight ratatui layer: a 42-column right sidebar docks on terminals wider than 120 columns (raised surface, selected bot name/status, two-line bot list, connection/endpoint footer) and `Ctrl+B` toggles it — on narrow terminals the same sidebar opens as a right overlay over a dimmed main pane. Chat uses 2-column side margins, full-width raised user blocks with a `┃` border, 3-column-indented assistant Markdown with a `bot · DS-Bot` meta line, a bordered prompt box whose multiline textarea grows up to `max(H/3, 6)` rows, and a one-line footer with connection info and opencode-style key hints. Connection status + bot list (preferred bot selected by id/name, otherwise the first with a notice), with local status on the selected bot and active/idle on other bots.
- Streaming replies via SSE (`delta`, `human.required`, `run.resumed`, terminal events), cancellation with `Ctrl+X`, and resume with `Ctrl+R` (including `Last-Event-ID` automatic retries).
- Bot history paging (`PageUp` at the top loads older messages), merged with the live conversation using stable entry IDs. History is the long-lived DS-Bot bot conversation history, **not** a DSH native session.
- Approval and question modals (`Enter` to submit, `Esc` to close, `Ctrl+A` to reopen); `secret`, `browser_hold`, `view`, privacy/local approvals, and `canRespondViaApi: false` must be handled in the desktop, mobile, or web interface and are never answered or faked through the API.
- Interactive controls: `Enter` send, `Shift+Enter`/`Ctrl+Enter`/`Alt+Enter`/`Ctrl+J` insert a newline, `↑`/`↓` move the cursor across wrapped input lines (falling back to conversation scrolling), `Tab`/`Shift+Tab` switch bot (no active run), `Ctrl+B` toggle the sidebar (dock on wide terminals / overlay on narrow ones), `F1` help, `Ctrl+Q` normal exit, `Ctrl+C` quit immediately; `q` is an ordinary input character; `Esc` closes modals/Help/sidebar overlay and never quits or cancels the stream. Bracketed paste preserves newlines in the chat input (never triggers Enter) and folds pasted newlines in single-line modal answers. All UI strings are localized (zh-CN/en); `NO_COLOR` disables colors.
- Markdown rendering for **every** message (user, assistant, system and error, historical and streaming) via `tui-markdown 0.3.15` with its default `highlight-code` (syntect) highlighting: headings, bold/italic, lists, links, inline code, tables and fenced code blocks. `mermaid` fenced code blocks are drawn as diagrams (flowchart, sequence, state, timeline, gitGraph, gantt) by a standalone module ported from `anomalyco/opencode`'s `packages/cli-rs/crates/mermaid` (MIT); invalid diagrams fall back to the code block and incomplete streaming input never panics. Styles follow the TUI's dark/light semantic palette aligned with opencode's `opencode` theme tokens (`DSH_GLANCE_THEME`, `COLORFGBG`; `NO_COLOR` renders in the terminal defaults).

Dependencies: Rust `ratatui 0.30.2`, `crossterm 0.29`, `tui-input 0.15.6`, `tui-markdown 0.3.15` (with `syntect`; code theme `Base16OceanDark` in dark mode and `Base16OceanLight` in light mode), `indexmap`, `regex`, `unicode-segmentation`, and `reqwest` with the `stream` feature — no new C system libraries, no Node/JavaScript runtime, and no new configuration keys.

Ghostty OSC 7501 program status:

- Reports `idle` / `working` / `blocked` / `done` / `error` with `app=dsh-glance` (blocked kinds `permission` / `question` / `auth`; no `progress` field) only when stdout is an interactive TTY. No capability probe is sent and `state=clear` is never sent on exit, leaving `done`/`error` for the user; a bot switch emits a fresh `idle` with the new title.
- Enabled by default; `DSH_GLANCE_PROGRAM_STATUS` is matched case-insensitively without trimming: unset or an exact empty value means enabled; exact `1`/`true`/`yes`/`on` means enabled; any other value (including `0`/`false`/`no`/`off` and values with stray spaces) disables it. Example: `DSH_GLANCE_PROGRAM_STATUS=0 dsh-glance --tui`.

Limitations: one active run at a time (sending and bot switching are blocked while active; cancel first); no attachments/image upload, history search/edit/delete, or mouse; question answers are single-select and custom answers follow server validation; other bots show only active/idle from `GET /v1/bots`; no configuration hot reload (`ui.language` takes effect when reopening); 429 responses show guidance without `Retry-After`; cancelling before a `runId` is received aborts only the local stream. See the [User Guide](../../../docs/dsh-glance/GUIDE.md), [Configuration](../../../docs/dsh-glance/CONFIGURATION.md), and [SPEC](../../../docs/dsh-glance/SPEC.md) for details.

---

## Documentation

Technical details, configuration keys, and developer workflows live in focused guides:

| Document | What's Inside |
| :--- | :--- |
| [User Guide](../../../docs/dsh-glance/GUIDE.md) | Installation, onboarding, DSH login flow, controls, CLI flags, Wayland/niri rules, and known limitations |
| [Configuration & Plugin](../../../docs/dsh-glance/CONFIGURATION.md) | Full `config.toml` reference, hot-reload vs restart rules, language resolution, and DSH plugin endpoints |
| [Native Desktop Pet](../../../docs/dsh-glance/DESKTOP_PET.md) | Asset discovery, pet packs, GStreamer playback, Wayland input shaping, physics, and resource footprint |
| [Development & Verification](../../../docs/dsh-glance/DEVELOPMENT.md) | Guix dev shell, `justfile` recipes, static gates, i18n checks, and live Wayland testing |
| [Architecture Map](../../../docs/dsh-glance/engineering/ARCHITECTURE.md) | Runtime topology, module boundaries, and state ownership |

---

## License & Attribution

- **Code**: Licensed under the [MITNC-1.0](LICENSE) license.
- **Desktop Pet Artwork**: Runtime-compatible with [dsh-pet](https://github.com/PC2005-cloud/dsh-pet) v0.4.14 (code licensed under MIT; assets treated as **CC BY-NC-SA 4.0** — attribution, non-commercial, share-alike). `dsh-glance` does **not** bundle or distribute any pet assets; it only reads assets already present on your machine or downloaded on demand to your local data directory.

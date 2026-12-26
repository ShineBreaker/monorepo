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
      <h3>⚡ Quick Prompt, One Step &amp; Big Bang</h3>
      <p>
        Short-click the badge/pet (or bind <code>dsh-glance --toggle-prompt</code>) for an instant native prompt bar with <strong>One Step</strong> contextual quick actions. Drop files, URLs, images, or text straight onto the companion, or trigger <strong>Big Bang</strong> (<code>dsh-glance --big-bang</code> or middle-click) to split text into word/sentence chips, click or press-and-drag sweep across ranges, and dispatch directly to DSH.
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
        Includes zero-dependency <strong>DSH plugins</strong>: the main plugin adds a <em>Desktop Companion</em> page right inside DSH Settings—complete with a live blur preview, pet picker, 1-click asset downloader, hot-reload config, and automatic login sync on DSH 0.3.0+—while the bundled DS Bot adapter plugin keeps the current page visible behind DS Bot's settings search and lets its full settings sheet fill the window.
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
        A fast, minimalist Rust <strong>ratatui</strong> terminal chat with OpenCode-style workflows: workspace mode connects to native DSH sessions with a <code>Ctrl+P</code> command palette, <code>Ctrl+X</code> leader chords, interactive <code>/</code> slash &amp; <code>@</code> file popups, session search/rename/fork/archive/pin, reasoning effort, multi-select questions, and copy/export/theme; switch anytime to DS-Bot mode with streaming replies and paged history. Runs without GTK/WebKit via <code>dsh-glance --tui [DIR]</code>.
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
1. Installs the bundled **dsh-glance settings plugin** and **dsh-glance DS Bot adapter plugin** into your DSH `web` profile (with automatic login sync on DSH 0.3.0+), and recommends the DSH 0.4-compatible DS Bot `0.4.16-alpha.11` build.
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
dsh-glance --big-bang           # Open Big Bang word/sentence splitter from clipboard
dsh-glance --status             # Print connection, window, and companion status
dsh-glance --quit               # Quit gracefully
dsh-glance --tui [DIR]          # Open the terminal UI (workspace mode; Ctrl+T for Bot; interactive TTY required)
```

---

## Terminal UI (`--tui`)

`dsh-glance --tui [DIR]` starts the same binary as a foreground terminal UI. It runs before GTK/WebKit initialization, needs no `DISPLAY`/`WAYLAND_DISPLAY`, does not use the daemon's single-instance IPC, and can run alongside the desktop daemon and other TUI sessions.

- **Workspace mode (default)** uses the current directory (or `DIR`) as the workspace and connects directly to the local `dsh web` over the native DSH client. It opens on an opencode-layout home screen with its own 6-line ASCII-art `dsh-glance` logo (75-column centered prompt, footer with directory/hints, bottom margin), a clickable two-segment `Chat / Bot` toggle at the bottom-left symmetric with the version number at the bottom-right, then renders sessions with user blocks, agent replies, collapsed low-contrast rows for system prompts/context injections/thinking/tool calls (click any row to expand), code-edit cards previewing at most five diff lines (click to expand the full diff), sidebar workspace/session groups plus **Unclassified**, and approvals/questions. It supports model selection (`Ctrl+G`), new session (`Ctrl+N`), restoring previous sessions (`Ctrl+S` or sidebar; `session/follow`), opening directories (`Ctrl+O`), and adding a new directory as a workspace on demand (**No** puts its sessions under **Unclassified**). DSH credentials/launch URL are read from the existing native setup and no new cookie is written back to disk.
- **Bot mode** talks to the DS-Bot local API (no DSH WebUI required) and is reachable with `Ctrl+T`, the bottom-left `Chat / Bot` toggle on home, or the footer mode chip in session/Bot views. It shows the left 24-column bot sidebar by default (≥48 columns; overlay drawer on narrower terminals) with clickable expand/collapse buttons in both the sidebar header and footer (`Ctrl+B`, `Ctrl+X b`, or `/sidebar`), streaming replies, paged bot history (DS-Bot's long-lived bot conversation history, not a DSH session), approvals/questions, run cancel/resume, and DS-Bot token/scope handling.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY dsh-glance --tui                 # current directory, opencode home
env -u DISPLAY -u WAYLAND_DISPLAY dsh-glance --tui ~/Projects/demo # ask to add a new workspace
```

Configuration is **read-only** for both modes and adds no new keys: a missing `config.toml` is not created or written, falling back to environment variables and candidate DSH homes with a non-blocking notice. Workspace mode reads the existing `[dsh]` connection plus saved DSH launch URL/session credentials; Bot mode uses `pet.ds_bot_endpoint`/`pet.ds_bot_token`, `DS_BOT_API_ENDPOINT`/the token environment variable, or `bot/api-endpoint.json` under a candidate DSH home (`dsh.home`, `DSH_HOME`, `~/.local/share/dsh`, `~/.dsh`, `~/.ds-bot`) and loopback `http://` endpoints (`127.0.0.1`, `localhost`, `[::1]`). `pet.ds_bot_enabled` is **not** required for the TUI; DS-Bot binding failures only affect Bot mode (shown with guidance and a clickable mode chip back to Workspace) and never silently fall back to a DSH session. Tokens are never displayed in the UI, logs, or OSC output.

- `--tui` must be the first argument and accepts no second argument or one existing directory. Extra/invalid arguments or an invalid directory exit `2`; non-TTY or terminal init errors exit `1`; normal `Ctrl+Q` exit `0`; `Ctrl+C` stops an active generation on the first press and exits `130` on the second (or when idle)/SIGINT; SIGTERM `143`. stdin and stdout must be an interactive TTY. Every exit path restores raw mode, leaves the alternate screen, disables bracketed paste and mouse capture, and sends the cursor **Show** sequence (panic restoration is best-effort).
- **Keyboard-first + mouse**: `Enter` sends; `Shift+Enter`/`Ctrl+Enter`/`Alt+Enter`/`Ctrl+J` inserts a newline; `↑`/`↓` move across wrapped input lines or scroll the conversation (plus prompt history at edges); `Ctrl+W`/`Alt+Backspace`/word movement/`Ctrl+Z`/`Ctrl+Y`/`Ctrl+Shift+Z` undo/redo and `Ctrl+X e` opens `$EDITOR`; `PageUp`/`PageDown`/`Ctrl+End` scroll; `Ctrl+P` opens the command palette, `Ctrl+X` enters leader chords (`n`/`l`/`s`/`m`/`t`/`d`/`f`/`r`/`a`/`p`/`c`/`x`/`e`/`b`/`q` and `Ctrl+X Ctrl+X` or `Esc Esc` cancel), `Ctrl+N` new session, `Ctrl+S` searchable session picker, `Ctrl+G` searchable model picker, `Ctrl+O` open directory, `Ctrl+B` toggle the sidebar (Bot left 24-column sidebar shown by default ≥48 columns with clickable expand/collapse buttons, Workspace right 42-column sidebar docked above 120 columns; overlay drawer when narrower), `Ctrl+L` reload current session, `Ctrl+R`/`F5` refresh or retry connection, `Ctrl+T` switch mode, `F1` help, `Esc` close overlays. The TUI requests kitty keyboard-protocol disambiguation so supporting terminals (Ghostty/kitty) deliver `Shift+Enter`/`Ctrl+Enter` distinctly; legacy terminals can use `Ctrl+J`/`Alt+Enter` for newlines. In Bot mode `Tab`/`Shift+Tab` switch bots and `Ctrl+A` reopens a pending modal. Mouse capture supports wheel scrolling, clicking sidebars/sessions/New session, the bottom-left `Chat / Bot` toggle (or footer mode chip), collapsed transcript rows and code-edit cards to expand/collapse, the prompt model button, prompt caret placement, and modal choices/buttons; drag, double-click, and right-click menus are not supported. `Ctrl+V` or middle click pastes clipboard text, file paths, or a clipboard image saved to a temporary path. Typing `/` opens an interactive fuzzy slash-command popup (`/new`, `/clear`, `/sessions`, `/resume`, `/search`, `/rename`, `/fork`, `/archive`, `/pin`, `/model`, `/effort`, `/open`, `/details`, `/copy`, `/export`, `/theme`, `/editor`, `/help`, `/quit` plus DSH commands via `commands/list` and `commands/execute`), and `@` opens an interactive workspace file-mention popup; unknown `/...` input stays a normal prompt.
- **Shared rendering**: chat input is multiline (`MultilineInput`) while modal inputs stay single-line; bracketed paste preserves chat newlines without submitting (file URIs and quoted or escaped existing paths are normalized to local paths); a fixed status row above the prompt shows the generating model/bot, leader hints, or completion status, and auto-follow resumes once the transcript returns to the bottom. Bot messages and visible Workspace agent/user entries render Markdown through `tui-markdown 0.3.15` with syntect code highlighting and an O(1) revision-keyed render cache with viewport slicing, while collapsed Workspace system/thinking/tool/code-edit rows use low-contrast sanitized text and LCS-style diff previews. Colors follow opencode's `opencode` dark/light palette (`DSH_GLANCE_THEME`, `COLORFGBG`, or `/theme` toggle; `NO_COLOR` uses terminal defaults). All UI strings support zh-CN/en.
- **Ghostty OSC 7501** program status is emitted with `app=dsh-glance` only when stdout is an interactive TTY; states are `idle`/`working`/`blocked`/`done`/`error`, blocked kinds `permission`/`question`/`auth`, no capability probe, no `progress`, and never `state=clear` on exit. `DSH_GLANCE_PROGRAM_STATUS` is matched case-insensitively without trimming: unset or exactly empty → enabled; exact `1`/`true`/`yes`/`on` → enabled; anything else (including `0`/`false`/`no`/`off` and stray spaces) → disabled.

Dependencies: Rust `ratatui 0.30.2`, `crossterm 0.29`, `tui-input 0.15.6`, `tui-markdown 0.3.15` (with `syntect`; `Base16OceanDark` in dark mode, `Base16OceanLight` in light mode), `reqwest` (`stream` and `query` features), and `tokio-tungstenite 0.30` for native DSH mux — no new C system libraries, no Node/JavaScript runtime, and no new configuration keys.

Limitations: workspace mode does not cover every opencode route/feature (no attachments/images/file upload or drag-and-drop (clipboard images are inserted as temporary paths, not uploaded), no custom agents, drag/double-click/right-click, custom themes beyond dark/light toggle, or custom model IDs; only `approval/request` and `user-questions/request` waterfalls are answered). Bot mode keeps one active run at a time (sending/bot switching blocked while active; cancel first), supports single-select questions with server-validated custom answers, shows other bots only as active/idle from `GET /v1/bots`, has no attachments/image upload or history search/edit/delete, and returns 429 guidance without a delay. No configuration hot reload (`ui.language` takes effect on reopen). Tests never send real bot/DSH traffic; see [SPEC §4.10](../../../docs/dsh-glance/SPEC.md) for the full contract.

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

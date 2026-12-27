# User Guide

> **拆分说明**：DSH WebKit6 主窗口、DSH 外观插件与 `[main_window]`/`[theme]` 配置已迁至独立项目 [`dsh-glance`](../dsh-glance/GUIDE.md)（`~/.config/dsh-glance`）。本文中涉及内置 WebKit 主窗口/插件的段落为历史说明；bot-glance 现在将 `--open-main` / `--open-session` 与 Quick Prompt/提醒条跳转统一转为 `dsh://open` / `dsh://session/<id>` 深链，交给 `[dsh].frontend` 配置的前端（当前仅 `dsh-glance`）。


This guide covers installation, first-run onboarding, multi-backend usage (DSH and Alma), DSH authentication, daily desktop companion controls, the native settings center, CLI commands, and Wayland compositor integration.

## Installation

Prerequisites for running the app:

- A Wayland compositor supporting `wlr-layer-shell` (verified on **niri**)
- Optional: a local [DeepSeek Harness](https://github.com/deepseek-ai) (`dsh web`) installation for the DSH backend (the DSH main window requires the `dsh-webview` build feature)
- Optional: a local Alma 0.4 service for the Alma backend (never needs WebKit)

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

The Guix package installs `$out/bin/bot-glance` (wrapped with GTK, WebKit, locale, GStreamer, and gdk-pixbuf environment paths), `$out/share/applications/bot-glance.desktop` (`Name=BOT Glance`, `Exec` launches the resident companion without forcing the DSH main window), `$out/share/bot-glance/plugin/` (pure-JS DSH appearance plugin), `$out/share/bot-glance/dsbot-plugin/` (pure-JS DS Bot adapter plugin), and `$out/share/bot-glance/alma-plugin/` (zero-dependency Alma bridge plugin).

### Build from source

On other modern Linux distributions (Ubuntu 26.04, Fedora 43/44, and similar stacks with GTK 4.20+ and GStreamer 1.26+), install the dependencies listed in [docs/RELEASE.md](RELEASE.md) and run `just app-build` (or `cargo build --release --locked`). No Guix is required. `just pkg-deb`, `just pkg-rpm`, and `just pkg-appimage` build packages from the release binary on their target systems.

Packaged binaries run directly in a normal shell without `guix shell`. The package installs the **BOT Glance** desktop entry (`Icon=bot-glance`) and the bundled application icon under `share/icons/hicolor/{scalable,512x512}/apps/`, so launchers show the icon automatically.

## First-Run Onboarding

`bot-glance` starts as a resident desktop companion (floating badge or native pet) without opening any window by default. Startup only opens the DSH main window when `main_window.open_on_startup = true`; an unfinished legacy onboarding state never forces the main window open. The companion and tray stay usable even when no backend is enabled.

Configuration is split between two on-demand entry points:

- `bot-glance --open-settings` opens the native GTK4 settings center (four pages, no WebKit dependency) for DSH / Alma backends, pets and assets, Quick Prompt interaction, language and main-window preferences. See [Settings Center](#settings-center).
- `bot-glance --open-main` launches `dsh://open` through the configured DSH frontend (`dsh-glance`); `--open-session <id>` launches `dsh://session/<id>`. With the DSH backend disabled or an unsupported frontend it falls back to the backend page of the settings center.

When the DSH main window is available and onboarding is not completed, the main window shows a 5-step setup wizard:

1. **Welcome**: Introduces the desktop companion and optional DSH workspace window.
2. **Plugins & Assets**: Auto-detects status and lets you toggle:
   - **bot-glance DSH appearance plugin**: Exposes only the 7 appearance fields in DSH (window opacity/blur/blur radius/transparent CSS, theme palette/variant/custom colors) and keeps the automatic `launch-url` sync on DSH 0.3.0+. It no longer carries the desktop companion settings panel. If broken local bundle links block installation, a cleanup action removes them first.
   - **bot-glance DS Bot adapter plugin**: Keeps the current page visible behind DS Bot's settings search and makes its full settings sheet fill the `bot-glance` window.
   - **DS Bot (recommended)**: Installs the DSH 0.4-compatible `ds-bot` alpha build (`0.4.16-alpha.11`) with theme and UI adaptation included.
   - **Pet assets**: Downloads `dsh-pet` v0.4.14 artwork natively from npm (via jsDelivr) into `${XDG_DATA_HOME:-~/.local/share}/bot-glance/pet-assets` without installing the `dsh-pet` web plugin. The same download is available in the settings center's **Pet & Appearance** page; once present, the native desktop pet activates automatically.
3. **Connect to DSH**: If the settings plugin is installed, restarting `dsh web` automatically syncs the startup line; click **Check again**, or expand **Paste startup line manually** to paste `dsh web: http://…/?token=…` or the URL. The launch URL can also be saved from the settings center.
4. **Controls**: Quick overview of badge/pet gestures, system tray, shortcuts, and settings.
5. **Finish**: Opens DSH immediately if connected, or lands on the standalone connection page waiting for credentials.

One-time UI state (`onboarding_completed` and `widget_hint_shown`) is stored separately in `${XDG_CONFIG_HOME:-~/.config}/bot-glance/ui-state` so `config.toml` stays clean. The Alma backend is configured entirely from the settings center and does not use this wizard.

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

`bot-glance` runs as a single background instance (`org.botglance.App`) with a native `gtk4-layer-shell` companion—either a minimal translucent floating badge or an animated native desktop pet when pet assets are present. The companion, badge and tray remain available without any enabled backend.

| Action | Floating Badge | Native Desktop Pet |
| :--- | :--- | :--- |
| **Short left-click** | Toggle Quick Prompt panel | Toggle Quick Prompt + click animation / wake from sleep |
| **Hold & drag** (`widget.long_press_ms`, default 280 ms) | Move freely; persists `widget.pos_x/pos_y` | Drag / throw / sling with physics; persists `[pet.positions.<id>]` |
| **Drop local files** | Opens Quick Prompt with absolute paths attached as text | Same |
| **Right-click** | Quick prompt, Settings, Big Bang, Reconnect, Actions/Display, Reload config, About, Quit (plus Sleep/Wake and Reset position on the pet) | Same; *Open main window* appears first only when the DSH main window is available |

The context menu varies with state: **Open main window** is shown only when the `dsh-webview` feature is compiled in and `backends.dsh.enabled = true`; **New chat** is hidden while DS-Bot is bound (`pet.ds_bot_enabled` with a non-empty `pet.ds_bot_id`).

### Quick Prompt Panel
- A **Bot target chip** in the panel header selects where the prompt goes: **Follow most recently active Bot** (the default) or a fixed `backend · bot` from any enabled backend (Alma or DSH). Disabling a backend automatically resets a fixed target on that backend to *follow most recently active*. With no enabled backend, the chip shows an empty state with a button to open the backend settings page.
- `Enter` sends to the selected target. For DSH workspace sessions it creates a session (`session/create` + `session/prompt`, using the first dropped file's parent directory as `cwd` if files are attached); Alma / DS-Bot targets go through `BackendManager`. `Shift+Enter` inserts a newline; `Esc`, clicking the close button, or clicking outside dismisses the panel.
- Text and attached paths stay intact while sending and are preserved with an error message if submission fails.

### Session Notifications (Toasts)
- **Needs input / Error**: Sticky native toast beside the companion until dismissed or clicked.
- **Done**: Auto-dismisses after `widget.done_toast_secs` (default `6` seconds; `0` disables).
- Clicking a DSH toast opens the main window and jumps straight to that session. Clicking an Alma toast opens the Alma desktop window on that thread through the registered `alma://thread/<id>` URL scheme (with no thread id it only brings Alma to the front). The URI is launched through the GDK app launch context, which obtains a standard Wayland `xdg-activation` token from the last input serial (or an X11 startup ID); `xdg-open` is kept as a fallback. Because Alma's asynchronous single-instance dispatch drops the token before focusing, bot-glance also activates the Alma window through the standard `zwlr_foreign_toplevel_manager_v1` Wayland protocol (supported by niri, sway, Hyprland/wlroots and other compositors), with no compositor-specific CLI. The Quick Prompt open button follows the selected target: an Alma Bot opens Alma's window/thread, while a DSH target opens the DSH main window when available.

### Settings Center
`bot-glance --open-settings` (or *Settings* in the tray/context menu) opens a native GTK4 window with four pages. It does not depend on WebKit and works without any enabled backend:

- **Backends & Plugins**: one illustrated card per backend (DSH, Alma) with a vector backend mark, detection summary, live status pill (ready/states such as connecting/working and connected) and a hot switch. The page header has a **Refresh** button that re-probes all backends and reloads every enabled backend's bot list; each enabled card has a **Reconnect** button that restarts its live subscription/bridge and refreshes that backend's bots. Turning a switch on runs an idempotent enable flow: probe the local service, install/update the bundled plugin, connect and validate. Expanded advanced controls cover the default Bot, endpoints, plugin state / resync / explicit uninstall, and diagnostics. Disabling stops the real-time connection while keeping the configuration. With no backend enabled, no connection is attempted and the companion/tray stay running.
  - DSH installs `plugins/bot-glance-dsh-plugin` and `plugins/bot-glance-dsbot-plugin` through `dsh plugin --profile web add file:...` from the install prefix (`share/bot-glance/{plugin,dsbot-plugin}`) or source tree; the DSH home and a manually pasted launch line can be set here.
  - Alma accepts only loopback `http://` endpoints (`127.0.0.1`, `localhost`, `[::1]`, no credentials/query/fragment), normalizes the trailing slash, and installs `plugins/bot-glance-alma-plugin` through the local Alma API.
- **Pet & Appearance**: desktop form as three illustrated choice cards (desktop pet / minimal badge / hidden), installed pet forms with local preview thumbnails, pet layer, reset stored pet positions, badge size with live circular preview, opacity with transparency swatch + slider + percentage readout, custom icon, reset badge position, and native Rust download/update of `dsh-pet` v0.4.14 assets into `${XDG_DATA_HOME:-~/.local/share}/bot-glance/pet-assets`.
- **Assistant & Interaction**: Quick Prompt default working directory (DSH new sessions only), auto-new-session interval, long-press drag threshold, done-toast duration, and the DS-Bot binding (switch + bot id). Edits save and apply immediately.
- **General**: language selection with 3 options—**简体中文** (`zh-CN`), **English** (`en`), and **跟随系统** (`auto`, follow system locale)—re-detect backends, open the log directory, and DSH main-window preferences (`open_on_startup`, idle destroy). Language changes take effect after restart. `UiConfig::default()` sets `ui.language = "zh-CN"` (`DEFAULT_LANGUAGE`), and `ui.language` accepts only `zh-CN`, `en`, or `auto`; `BOT_GLANCE_LANG` overrides the configured value at runtime.

### Main Window & System Tray
- **DSH main window (conditional)**: Available only when compiled with the `dsh-webview` feature (default on) and `backends.dsh.enabled = true`. It loads WebKit6 lazily on first open; closing (`Ctrl+W` or compositor close) hides the window, and after `main_window.idle_destroy_secs` (default `600` seconds) WebKit processes are destroyed to reclaim memory. When the window is unavailable, `--open-main` / `--open-session` and the menu/tray entry point open the settings center's backend page instead. Alma never uses the WebKit main window.
- **Main window shortcuts**: `Ctrl+W` hide · `F5` / `Ctrl+R` reload · `Ctrl+=` / `Ctrl+-` / `Ctrl+0` zoom.
- **System tray**: Exposes a `StatusNotifierItem` + `DBusMenu` icon (`BOT Glance`). Right-click offers *Settings*, *Quick prompt*, *Reconnect*, and *Quit BOT Glance*; *Open main window* is shown only when the DSH main window is available (left-click activates the tray item and routes through the same open-main action, degrading to backend settings when unavailable).
- **Colors & theme**: In the slimmed `bot-glance` page of DSH settings, the 7 appearance fields are: `main_window.opacity` (0–1), `main_window.blur`, `main_window.blur_radius` (0–128), `main_window.inject_transparent_css`, `theme.palette` (`dsh`, `onedark`, `nord`, `solarized-dark`, `solarized-light`, `gruvbox-dark`, `gruvbox-light`, `github`, `default-dark`, `default-light`, `custom`), `theme.variant` (`base24` or `base16`), and `theme.custom_colors` (a JSON array of 16 or 24 color strings, used with palette `custom`; `dsh` leaves the DSH colors untouched). Saving hot-reloads the theme without restart. The native GTK surfaces (badge / pet / settings center) keep the system theme and do not follow these colors; window-level transparency setup requires a restart.

## Terminal UI (`dsh-tui`)

The terminal interface was extracted into a standalone top-level project at [`apps/agents/dsh-tui/`](../../apps/agents/dsh-tui/README.md) (`dsh-tui`). It is a self-contained DSH Workspace + DS-Bot Bot terminal client with zero GTK/WebKit/GStreamer dependencies, its own config namespace (`~/.config/dsh-tui`, `DSH_TUI_*`), OSC 7501 identity (`app=dsh-tui`), CI profile (`rust`) and `dsh-tui-v*` release (source archives). `bot-glance` no longer accepts `--tui` and ships no TUI dependencies or i18n catalog. See [`docs/dsh-tui/GUIDE.md`](../dsh-tui/GUIDE.md), [`docs/dsh-tui/SPEC.md`](../dsh-tui/SPEC.md) and [`docs/dsh-tui/RELEASE.md`](../dsh-tui/RELEASE.md).

## CLI Reference

Repeated invocations route over `GApplication` IPC to the running instance:

```sh
bot-glance                      # Start background daemon and show desktop companion
bot-glance --open-settings      # Open the native settings center (Backends & Plugins / Pet & Appearance / Assistant & Interaction / General)
bot-glance --open-main          # Open or focus the DSH main window (falls back to backend settings when unavailable)
bot-glance --open-session <ID>  # Open main window and jump to a specific session (same fallback as --open-main)
bot-glance --toggle-prompt      # Toggle the Quick Prompt panel (great for keybindings)
bot-glance --big-bang           # Open Big Bang word/sentence splitter from clipboard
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

The terminal interface lives in the standalone [`dsh-tui`](../dsh-tui/GUIDE.md) project; `bot-glance` has no `--tui` flag.

## Known Scope & Limitations

- **Single primary output**: Floating companion coordinates are clamped to the first monitor reported by GDK at startup; multi-monitor spanning is not implemented.
- **Fullscreen direct scanout**: When an active workspace has a window filling the entire output, compositors like niri use direct scanout and throttle `Top`-layer surfaces underneath it.
- **Wayland IME & focus**: Quick Prompt uses `KeyboardMode::OnDemand`; real-world IME composition depends on compositor focus behavior.
- **Desktop entry icon**: The package bundles the BOT Glance application icon (`assets/bot-glance.svg` and 512×512 `assets/bot-glance.png`), installed under `share/icons/hicolor/{scalable,512x512}/apps/` and referenced by `Icon=bot-glance` in `assets/bot-glance.desktop`.
- **Env var overrides**: `DSH_URL` and `DSH_HOME` overrides take effect at runtime without being shown in the DSH web settings UI.
- **DSH main window availability**: Requires both the `dsh-webview` Cargo feature and `backends.dsh.enabled = true`. Without either, `--open-main` / `--open-session` and menu entries open the backend settings page; `--eval` is only meaningful with a live WebView.
- **Alma backend limits**: Alma exposes no approvals/questions protocol, so its `BackendCapabilities.approvals` / `questions` are `false` and `respond_action` returns `Unavailable`. Cancelling a run sends a `stop_generation` message over the `/ws/threads` WebSocket. Clicking an Alma toast only calls `POST /api/threads/<id>/activate` and shows a hint to switch to Alma—desktop focus is not faked.
- **Language defaults**: `UiConfig::default()` sets `ui.language = "zh-CN"` (`DEFAULT_LANGUAGE`); the General page offers 3 options (`zh-CN`, `en`, `auto`), applied on restart. Resolution order is `BOT_GLANCE_LANG` env override > `[ui].language` > system locale > `zh-CN`.
- **Tray watcher restarts**: The tray icon registers with `org.kde.StatusNotifierWatcher` at startup; if your shell/bar restarts later, restart `bot-glance` to re-register.

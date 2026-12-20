# User Guide

This guide covers installation, first-run onboarding, DSH authentication, daily desktop companion controls, CLI commands, and Wayland compositor integration.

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

## Known Scope & Limitations

- **Single primary output**: Floating companion coordinates are clamped to the first monitor reported by GDK at startup; multi-monitor spanning is not implemented.
- **Fullscreen direct scanout**: When an active workspace has a window filling the entire output, compositors like niri use direct scanout and throttle `Top`-layer surfaces underneath it.
- **Wayland IME & focus**: Quick Prompt uses `KeyboardMode::OnDemand`; real-world IME composition depends on compositor focus behavior.
- **Desktop entry icon**: No icon asset is bundled; launchers display a fallback icon unless you provide one.
- **Env var overrides**: `DSH_URL` and `DSH_HOME` overrides take effect at runtime without being shown in the DSH web settings UI.
- **Tray watcher restarts**: The tray icon registers with `org.kde.StatusNotifierWatcher` at startup; if your shell/bar restarts later, restart `dsh-glance` to re-register.

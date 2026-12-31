# User Guide

> **拆分说明**：DSH WebKit6 主窗口、DSH 外观插件与 `[main_window]`/`[theme]` 配置已迁至独立项目 [`dsh-glance`](../dsh-glance/GUIDE.md)（`~/.config/dsh-glance`）。本文中涉及内置 WebKit 主窗口/插件的段落为历史说明；bot-glance 默认唤起官方 DeepSeek Harness Desktop，需要按会话跳转时可在「连接」里选择 `dsh-glance`。


This guide covers installation, first-run onboarding, multi-backend usage (DSH and Alma), DSH authentication, daily desktop companion controls, the native settings center, CLI commands, and Wayland compositor integration.

## Installation

Prerequisites for running the app:

- A Wayland compositor supporting `wlr-layer-shell` (verified on **niri**)
- Optional: a local [DeepSeek Harness](https://github.com/deepseek-ai) (`dsh web`) installation for the DSH backend; the DSH workspace opens through the configured external frontend.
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

The Guix package installs the dual-process `bot-glance` (zero-GTK native Wayland + `libvpx` daemon) and `bot-glance-ui` (on-demand GTK4 UI), plus `$out/share/bot-glance/alma-plugin/` and `$out/share/bot-glance/dsh-plugin/`. The external DSH WebKit frontend lives in `dsh-glance`; bot-glance ships neither WebKit nor GStreamer.

### Build from source

On other modern Linux distributions (Ubuntu 26.04, Fedora 43/44, and similar stacks with `libvpx` and GTK 4.20+), install the dependencies listed in [docs/RELEASE.md](RELEASE.md) and run `just app-build` (or `cargo build --release --locked --workspace`). No Guix is required. `just pkg-deb`, `just pkg-rpm`, and `just pkg-appimage` build packages from the release binaries on their target systems.

Packaged binaries run directly in a normal shell without `guix shell`. The package installs the **BOT Glance** desktop entry (`Icon=bot-glance`) and the bundled application icon under `share/icons/hicolor/{scalable,512x512}/apps/`, so launchers show the icon automatically.

## First-Run Setup

`bot-glance` starts as a resident desktop companion and does not launch an onboarding wizard. It remains usable without an enabled backend. Use `bot-glance --open-settings` for backend setup, desktop-pet assets and interaction preferences.

- Configure DSH service/authentication in the native **Backends & Plugins** page. The app accepts a pasted launch URL and stores it with private file permissions; it can also read the DSH frontend's shared launch URL when available.
- **General → DSH frontend** selects which app `bot-glance --open-main` opens. By default, install DeepSeek Harness Desktop and make `deepseek-harness` available on `PATH`. Desktop 0.4.0-rc.1 opens its main window even for `--open-session <id>`; it does not support session links. Choose `dsh-glance` for direct session navigation. Existing explicit selections take precedence over the default.
- The frontend runs separately from the `dsh web` bridge. Selecting Desktop does not change the bridge endpoint, enable DSH or install plugins. The optional `dsh-glance` project owns its WebKit appearance settings and plugins.
- **Connections → Advanced → Plugin install profile** selects the DSH profile for the bundled plugin's status check, installation, resync and removal. It defaults to `desktop` (DeepSeek Harness Desktop); use `web` for a `dsh web` profile. For `desktop`, bot-glance automatically calls the CLI bundled with DeepSeek Harness Desktop because the regular `dsh` refuses to manage that reserved profile. Quit Desktop before updating its plugin, then reopen it.
- The separate `ui-state` file stores the desktop companion's one-time widget hint; it does not contain onboarding completion state.


## Authentication & Login Flow

`dsh web` generates an ephemeral launch token on startup and prints a startup line (`dsh web: http://127.0.0.1:3080/?token=…`). `bot-glance` authenticates like another browser:

1. **Automatic sync**: The dsh-glance DSH plugin writes valid DSH startup URLs to `${XDG_CONFIG_HOME:-~/.config}/dsh-glance/launch-url` (`0600`). When bot-glance has no private launch URL of its own, the DSH adapter reads this shared file as a fallback.
2. **Manual paste**: In bot-glance's native **Backends & Plugins** page, paste a startup line or launch URL. It is written to `${XDG_CONFIG_HOME:-~/.config}/bot-glance/launch-url` (`0600`) and takes precedence over the shared frontend file.
3. **Persistent session**: The DSH bridge exchanges the launch URL once (`GET` without following redirects) and stores the signed session cookie (`0600`) beside the selected launch URL. It reuses this cookie across `dsh web` restarts.

If credentials are missing or rejected, the DSH bridge waits for valid credentials and reconnects when its launch URL or session file changes. `bot-glance` has no DSH connection window; `dsh-glance` owns the WebKit connection UI.

Security boundaries:
- Never reads `$DSH_HOME/.credentials.yaml` or scrapes `dsh web` logs/stdout.
- Masks tokens in all log output and `--status` reports.
- `DSH_URL` overrides `dsh.url`; `DSH_HOME` overrides `dsh.home` (default `~/.dsh`).

## Desktop Companion & Controls

`bot-glance` runs as a single zero-GTK Wayland background daemon (`bot-glance`, listening on a configuration-specific `control-<hash>.sock` and the driver socket `bot-glance.sock`) rendering either a minimal translucent floating badge or an animated `libvpx` native desktop pet when pet assets are present. Complex windows (Settings, Quick Prompt, Big Bang, Toasts, context menus) are hosted by `bot-glance-ui`, spawned on demand and exiting after five idle seconds. An in-flight prompt or asset download keeps the UI alive until it finishes. The companion, badge and tray remain available without any enabled backend.

| Action | Floating Badge | Native Desktop Pet |
| :--- | :--- | :--- |
| **Short left-click** | Toggle Quick Prompt panel | Toggle Quick Prompt + click animation / wake from sleep |
| **Hold & drag** (`widget.long_press_ms`, default 280 ms) | Move freely; persists `widget.pos_x/pos_y` | Drag / throw / sling with physics; persists `[pet.positions.<id>]` |
| **Drop local files** | Opens Quick Prompt with absolute paths attached as text | Same |
| **Right-click** | Quick prompt, Big Bang, Reset position, Settings, Reconnect, Quit | Quick prompt, Settings, Big Bang, Actions, Sleep/Wake, Reset this pet, About. Backend and pack options vary. |

In the pet menu, a right arrow opens a group in the same window. Select the top row to go back, or use Left, Backspace or Escape. Escape closes the root menu. Right opens a focused group; Enter activates a focused row.

The context menu varies with state: **Open DSH frontend** is shown only when `backends.dsh.enabled = true` and the configured frontend is supported; **New chat** is hidden while DS-Bot is bound (`pet.ds_bot_enabled` with a non-empty `pet.ds_bot_id`).

Quick Prompt and Big Bang stay attached to the same pet when switching between them. Floating panels, menus and notifications follow the pet or badge across displays without reopening. Panels prefer the space below, notifications prefer the space above, and a tall panel can move to the side when neither fits. Settings remains an independent window.

### Quick Prompt Panel
- A **Bot target chip** in the panel header selects where the prompt goes: **Follow most recently active Bot** (the default) or a fixed `backend · bot` from any enabled backend (Alma or DSH). Disabling a backend automatically resets a fixed target on that backend to *follow most recently active*. With no enabled backend, the chip shows an empty state with a button to open the backend settings page.
- `Enter` sends to the selected target. For DSH workspace sessions it creates a session (`session/create` + `session/prompt`, using the first dropped file's parent directory as `cwd` if files are attached); Alma / DS-Bot targets go through `BackendManager`. `Shift+Enter` inserts a newline; `Esc`, clicking the close button, or clicking outside dismisses the panel.
- Text and attached paths stay intact while sending and are preserved with an error message if submission fails.

### Session Notifications (Toasts)
- **Needs input / Error**: Sticky native toast beside the companion until dismissed or clicked.
- **Done**: Auto-dismisses after `widget.done_toast_secs` (default `6` seconds; `0` disables).
- Clicking a DSH toast opens the official main window or jumps to that session in `dsh-glance`, depending on the selected frontend. Clicking an Alma toast opens the Alma desktop window on that thread through the registered `alma://thread/<id>` URL scheme (with no thread id it only brings Alma to the front). The URI is launched through the GDK app launch context, which obtains a standard Wayland `xdg-activation` token from the last input serial (or an X11 startup ID); `xdg-open` is kept as a fallback. Because Alma's asynchronous single-instance dispatch drops the token before focusing, bot-glance also activates the Alma window through the standard `zwlr_foreign_toplevel_manager_v1` Wayland protocol (supported by niri, sway, Hyprland/wlroots and other compositors), with no compositor-specific CLI. The Quick Prompt open button follows the selected target: an Alma Bot opens Alma's window/thread, while a DSH target opens the DSH main window when available.

### Settings Center
`bot-glance --open-settings` (or *Settings* in the tray/context menu) spawns `bot-glance-ui` with **five focused flat pages** (880×640 default, 740×540 minimum, `destroy()` on close and process exit 5 s later) plus embedded subviews (`← Back to appearance`, `Esc` navigates back before closing). It does not depend on WebKit and works without any enabled backend:

- **Connections**: status cards for Alma and DSH with official brand marks, dotted status pills, live toggle switches (collapsed when disabled), online bot chips, endpoint/launch-URL configuration, DSH frontend option cards and startup toggle, DSH session defaults (default cwd, auto new session presets + custom seconds, DS-Bot binding), DS-Bot API endpoint and masked token in the advanced section, plugin management, and the default Quick Prompt target (`Follow most recent` or grouped `Fixed default bot`).
- **Appearance**: visual desktop form thumbnail cards (desktop pet / minimal badge / hidden), grouped graphical pet gallery with real thumbnails (including `dsh-pet` preview and crisp pixel sprites), per-pet inspector with sliders and switches, window layer selector, live real-time badge preview stage, instant interface language switching (**简体中文** / **English** / **跟随系统**), plus embedded **Petdex Community** and **Portrait Editor** subviews.
- **Interaction & lines**: smooth sliders for drag hold and completion toast (`0` = Off), companion position reset, and a clickable speech-bubble lines preview with JSON import, template export and built-in restore.
- **Quotas**: live Cairo quota meter with semantic colors and vertical threshold tick marks, direct-click plan mini-bar list, source selection (Magpie / AI UsageBar; Magpie URL hidden when AI UsageBar is chosen), balance toggle, interactive threshold chips (`[ ≤ 20% × ] [ + ]`), three-state alert scope (`All` / `Display target` / `Selected` chips), and any-empty / all-empty / refill switches.
- **About**: brand hero with icon/version/tagline, recommended projects (featured `dsh-glance`, DeepSeek Harness, `dsh-pet`) opening in the default browser, config/log paths with one-click open-folder and copy actions, attribution, and copy diagnostics. `UiConfig::default()` sets `ui.language = "zh-CN"`, and `BOT_GLANCE_LANG` overrides the configured value at runtime.

### Main Window & System Tray
- **DSH frontend (conditional)**: `--open-main`, `--open-session`, prompt navigation and toast clicks dispatch `dsh://` links to the configured frontend when DSH is enabled and that frontend is supported. The `dsh-glance` application owns the WebKit window and its shortcuts; `bot-glance` has no WebKit runtime dependency. Unavailable frontends fall back to the backend settings page.
- **System tray**: Right-click **BOT Glance → Reset companion position** to restore all active pets to their initial positions or the badge to the bottom right. This does not open DSH, change hidden mode or clear inactive pets’ positions. The tray also offers Quick prompt, Big Bang, Settings, Reload configuration, Reconnect and Quit. Open DSH frontend is conditional.
- **Colors & theme**: Each external DSH frontend controls its own appearance. Native bot-glance surfaces use the system GTK theme.

## Terminal UI (`dsh-tui`)

The terminal interface was extracted into a standalone top-level project at [`apps/agents/dsh-tui/`](../../apps/agents/dsh-tui/README.md) (`dsh-tui`). It is a self-contained DSH Workspace + DS-Bot Bot terminal client with zero GTK/WebKit/GStreamer dependencies, its own config namespace (`~/.config/dsh-tui`, `DSH_TUI_*`), OSC 7501 identity (`app=dsh-tui`), CI profile (`rust`) and `dsh-tui-v*` release (source archives). `bot-glance` no longer accepts `--tui` and ships no TUI dependencies or i18n catalog. See [`docs/dsh-tui/GUIDE.md`](../dsh-tui/GUIDE.md), [`docs/dsh-tui/SPEC.md`](../dsh-tui/SPEC.md) and [`docs/dsh-tui/RELEASE.md`](../dsh-tui/RELEASE.md).

## CLI Reference

Repeated invocations route over the fast Unix socket (`control.sock`, `<2 ms`, zero GTK startup) to the running daemon:

```sh
bot-glance                      # Start background daemon and show desktop companion
bot-glance --open-settings      # Open the 5-page Settings Center (Connections / Appearance / Interaction / Quotas / General)
bot-glance --open-main          # Launch the configured DSH frontend (falls back to backend settings when unavailable)
bot-glance --open-session <ID>  # Open the official window or jump to <ID> in dsh-glance
bot-glance --toggle-prompt      # Toggle the Quick Prompt panel (great for keybindings)
bot-glance --big-bang           # Open Big Bang word/sentence splitter from clipboard
bot-glance --status             # Print connection, DSH frontend, and companion diagnostics
bot-glance --quit               # Quit the running daemon gracefully
```

By default only `warning` and above is logged (timestamps, level and module target included).
Debug flags via `BOT_GLANCE_DEBUG` (comma-separated):
- `1`, `true`, or `log`: defaults `RUST_LOG` to `debug`
- `wayland`, `gdk`: enables `WAYLAND_DEBUG=client` or `GDK_DEBUG=events,frames`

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
- **DSH frontend availability**: Requires `backends.dsh.enabled = true` and a supported `[dsh].frontend`. Otherwise `--open-main` / `--open-session` and menu entries open the backend settings page. `--eval` remains reserved but returns the localized unavailable result because this process does not host a WebView.
- **Alma backend limits**: Alma exposes no approvals/questions protocol, so its `BackendCapabilities.approvals` / `questions` are `false` and `respond_action` returns `Unavailable`. Cancelling a run sends a `stop_generation` message over the `/ws/threads` WebSocket. Clicking an Alma toast only calls `POST /api/threads/<id>/activate` and shows a hint to switch to Alma—desktop focus is not faked.
- **Language defaults**: `UiConfig::default()` sets `ui.language = "zh-CN"` (`DEFAULT_LANGUAGE`); the General page offers 3 options (`zh-CN`, `en`, `auto`), applied live. Resolution order is `BOT_GLANCE_LANG` env override > `[ui].language` > system locale > `zh-CN`.
- **Tray watcher restarts**: BOT Glance registers whenever `org.kde.StatusNotifierWatcher` appears or restarts. Without a tray, the default pet menu retains its management actions.

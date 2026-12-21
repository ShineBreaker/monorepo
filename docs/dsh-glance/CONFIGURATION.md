# Configuration & Plugin Reference

`dsh-glance` stores its configuration in `${XDG_CONFIG_HOME:-~/.config}/dsh-glance/config.toml` (auto-created with defaults on first launch). You can edit it directly or use the **Desktop Companion** panel inside DSH Settings.

## `config.toml` Reference

### `[dsh]` — DSH Service Connection

| Key | Type & Default | Effective | Notes |
| :--- | :--- | :--- | :--- |
| `url` | string (`"http://127.0.0.1:3080/"`) | Restart | HTTP/HTTPS base URL (no userinfo or `#fragment`). Overridden by `DSH_URL`. |
| `home` | string (`"~/.dsh"`) | Restart | DSH data directory (`~` expanded). Overridden by `DSH_HOME`. |
| `retry_max_attempts` | int (`5`) | Read-only | Fixed at 5 network retries. |
| `retry_step_secs` | int (`5`) | Read-only | Linear backoff step (`5s`, `10s`, `15s`, `20s`, `25s`). |

### `[main_window]` — WebKit Workspace Window

| Key | Type & Default | Effective | Notes |
| :--- | :--- | :--- | :--- |
| `width` | int (`1100`, `320..=7680`) | Restart | Initial window width. |
| `height` | int (`760`, `240..=4320`) | Restart | Initial window height. |
| `opacity` | float (`0.90`, `0.0..=1.0`) | **Immediate** | Window opacity. |
| `blur` | bool (`true`) | Restart | Enables native frosted-glass blur behind the window. |
| `blur_radius` | int (`20`, `0..=128`) | **Immediate** | Blur radius in pixels (when `blur = true`). |
| `inject_transparent_css` | bool (`true`) | Restart | Injects light/dark theme-aware transparent shell CSS into DSH WebUI. |
| `open_on_startup` | bool (`false`) | Restart | Opens the main window automatically on daemon startup. |
| `idle_destroy_enabled` | bool (`true`) | Restart | Enables lightweight mode (destroys WebView after closing). |
| `idle_destroy_secs` | int (`600`, `1..=86400`) | Restart | Seconds after hiding before freeing WebKit processes. |

### `[widget]` — Floating Badge & Shared Companion Behavior

| Key | Type & Default | Effective | Notes |
| :--- | :--- | :--- | :--- |
| `layer` | `"top"` \| `"overlay"` (`"top"`) | Restart | Wayland layer-shell layer for the floating badge. |
| `size` | int (`52`, `8..=256`) | **Immediate** | Badge diameter in logical pixels. |
| `opacity` | float (`0.92`, `0.0..=1.0`) | **Immediate** | Badge opacity. |
| `long_press_ms` | int (`280`, `50..=2000`) | **Immediate** | Hold threshold before dragging (shared by badge and desktop pet). |
| `pos_x`, `pos_y` | int (`-1`, `-1..=32768`) | **Immediate** | Saved position; `-1` snaps to bottom-right on first launch. |
| `icon_path` | string (`""`) | **Immediate** | Optional `.png` or `.svg` custom badge icon (`~` supported). |
| `done_toast_secs` | int (`6`, `0..=60`) | **Immediate** | Auto-hide delay for completion toasts (`0` disables). |

*(Legacy `widget.enabled` keys in older configs are ignored; use `pet.enabled` as the desktop companion master switch.)*

### `[pet]` & `[pet.positions.<id>]` — Native Desktop Pet

| Key | Type & Default | Effective | Notes |
| :--- | :--- | :--- | :--- |
| `enabled` | bool (`true`) | Restart | Master switch for the desktop companion (`false` hides both pet and badge). |
| `selected` | string (`""`) | Restart / Reload | Optional pet ID; empty shows all desktop-visible pets. |
| `assets_dir` | string (`""`) | Restart | Explicit directory with `config.jsonc` & `webm/` (absolute or `~`); empty auto-detects. |
| `layer` | `"overlay"` \| `"top"` (`"overlay"`) | Restart | Wayland layer-shell layer for the pet window. |
| `default_cwd` | string (`""`) | Restart | Default working directory for new pet sessions (absolute or `~`); empty keeps current behavior. |
| `auto_new_session_secs` | int (`3600`, `1..=86400`) | Restart | Idle seconds before a pet session is rotated to a new one. |
| `ds_bot_enabled` | bool (`false`) | **Immediate** | Bind the pet to a DS-Bot bot; the plugin then owns all context. The settings page shows this switch only when the current DSH profile has the `ds-bot` bundle installed, and hides `default_cwd` / `auto_new_session_secs` while it is on. While bound, the quick-prompt panel and the pet menu also hide their **New chat** action — DS-Bot manages sessions itself. Changing the binding reloads the bridge routing live; an unusable binding reports a clear error instead of silently starting a native session. |
| `ds_bot_id` | string (`""`) | **Immediate** | Bot id (or name) to bind; empty keeps the native session flow. The settings page presents DS Bot's bots as a dropdown (saving the bot id) with a refresh action and inline API errors; the list comes from `/api/dsh-glance/ds-bot/bots` via the DS-Bot API. |
| `ds_bot_endpoint` | string (`""`) | **Immediate** | DS-Bot API base URL (loopback http only); empty auto-discovers from `$DSH_HOME/bot/api-endpoint.json` (and `~/.local/share/dsh`, `~/.dsh`, `~/.ds-bot`); `DS_BOT_API_ENDPOINT` is also honored. The DS-Bot API server is off by default — enable it in DS Bot Settings → Connect → API. |
| `ds_bot_token` | string (`""`) | **Immediate** | DS-Bot Bearer token; empty reads the `DS_BOT_API_TOKEN` environment variable. Create an access token in DS Bot Settings → Connect → API; the settings page keeps endpoint/token under Advanced settings. |
| `[pet.positions.<id>]` | `x`, `y` (`-32768..=32768`) | Restart / Reload | Persisted logical coordinates per pet instance. |

### `[theme]` — DSH Main-UI Colors

| Key | Type & Default | Effective | Notes |
| :--- | :--- | :--- | :--- |
| `palette` | `"dsh"` \| `"onedark"` \| `"nord"` \| `"solarized-dark"` \| `"solarized-light"` \| `"gruvbox-dark"` \| `"gruvbox-light"` \| `"github"` \| `"default-dark"` \| `"default-light"` \| `"custom"` (`"dsh"`) | **Instant** (DSH WebUI, DS Bot) | `"dsh"` keeps DSH's own colors. Any other value remaps the scheme onto DSH's `--dsw-static-*` palette and publishes the scheme's slots as `--base00..--base17`, through DSH's official `ctx.theme.overrideTokens` layer; previewed and saved as you pick. The DS Bot interface follows the same scheme (see "DS Bot" below). |
| `variant` | `"base24"` \| `"base16"` (`"base24"`) | **Instant** (DSH WebUI) | `base24` also uses `base10/11` (two backgrounds deeper than `base00`) and `base12..17` (bright accent variants, used in dark mode for dark schemes). `base16` uses only the classic 16 colors. In the settings page it is the `BASE24` / `BASE16` badge on the selected scheme card — click to switch. Schemes that ship only 16 colors (the 16-color presets, or a custom array of 16) produce the same colors either way, so their badge is read-only. |
| `custom_colors` | string (`""`) | **Instant** (DSH WebUI) | JSON array of 16 or 24 CSS colors ordered from `base00` to `base17`, used only when `palette = "custom"`; a 16-color array is completed with the base24 fallback table; empty is valid. |

> How the remap works: every DSH gray step is matched by luminance onto the scheme's gray ramp, and each DSH accent step keeps its blend ratio against its main color while taking the scheme's accent. Both a light and a dark value are handed to DSH, which swaps them when the color scheme changes. Preset colors come from the [tinted-theming schemes](https://github.com/tinted-theming/schemes) repository.
>
> Theme coverage: the DSH WebUI follows the palette immediately. The native GTK companion (badge / pet / windows) keeps its system theme and does **not** follow these colors yet — the three surfaces are not guaranteed to match exactly in this release.
>
> DS Bot: when the `ds-bot` bundle is installed, its theme is taken over so the whole UI stays on one scheme. The scheme is registered over DS Bot's built-in themes through its public `window.dshBot` registry, and its own color settings (theme grid, accent picker and the "Colors" section) are hidden behind a one-line note with a button that jumps to this page. Fonts, font size, density, window background, message layout and animations stay untouched. `"dsh"` restores DS Bot's stock DeepSeek look. The mapping is fixed: the light UI takes background, sidebar, bubble and card from the bright end of the gray ramp and uses the darkest step as text; the dark UI takes them from the dark end and uses the brightest step as text; the user's bubble always takes the same step as the text color, with its label in the opposite step; the accent is base13 (its bright variant for dark schemes in Base24). An accent you picked by hand in DS Bot earlier is overridden too. Known limits: a self-made `my-*` theme that is selected in DS Bot bypasses the takeover — switch to any built-in theme; the hiding relies on DS Bot's `data-setting` / `data-tour` hooks and may need adjusting after a major DS Bot redesign; light/dark is still decided by DSH's appearance setting (DS Bot's web settings have no visible toggle of their own).

### `[ui]` — Interface Language

| Key | Type & Default | Effective | Notes |
| :--- | :--- | :--- | :--- |
| `language` | `"zh-CN"` \| `"en"` \| `"auto"` (`"zh-CN"`) | Restart (native UI) / **Instant** (settings page) | Display language across native UI, CLI prompts, and the DSH settings plugin. |

### Hot Reload Behavior

`dsh-glance` watches `${XDG_CONFIG_HOME:-~/.config}/dsh-glance` for atomic config replacements (`configuration reloaded`). Invalid edits log an error and keep the active configuration intact. Values marked **Immediate** above apply live; pet selection/position edits can also be reloaded via the pet's right-click **Reload config** menu item.

The DSH settings page saves every change on its own — there is no save button. Switches, choices and scheme cards are written at once; sliders, color swatches and text inputs are written once you stop (400–500 ms). A save still in flight is never overlapped by a second one, and the title shows only *Saving…* / *Saved* / the failure reason.

## Interface Language & Locale Resolution

Resolution precedence (highest to lowest):

1. `DSH_GLANCE_LANG` environment variable (`"zh-CN"`, `"en"`, or `"auto"`; unrecognized values log a warning and fall through).
2. `[ui].language` in `config.toml` (missing/legacy configs default to `"zh-CN"`).
3. Automatic detection (only when the active setting is `"auto"`):
   - **Native Rust UI**: checks `LC_ALL` → `LC_MESSAGES` → `LANG` → colon-separated `LANGUAGE`.
   - **DSH settings plugin**: checks `X-DSH-Glance-Locale` (from `navigator.languages` / `navigator.language`) → `Accept-Language` → host process `LC_ALL` / `LC_MESSAGES` / `LANG` / `LANGUAGE`.
4. Fallback: `"zh-CN"`.

Machine-readable diagnostic output (`dsh-glance --status` and debug heartbeats) stays in English regardless of `ui.language` (embedded failure reasons follow the active locale and remain token-redacted).

## DSH Settings Plugin (`dsh-glance-plugin/`)

The settings plugin is pure ESM/browser JavaScript with zero build steps or third-party dependencies.

### Installing Manually

You can install it from the onboarding wizard or via `dsh plugin`:

```sh
# From a source checkout:
dsh plugin --profile web add file:/path/to/dsh-glance/dsh-glance-plugin

# From a Guix package build or installed profile:
dsh plugin --profile web add file:$(guix build -L "$(git rev-parse --show-toplevel)/modules" -e "(@@ (monorepo packages dsh-glance) dsh-glance)")/share/dsh-glance/plugin
dsh plugin --profile web add file:$HOME/.guix-profile/share/dsh-glance/plugin
```

Restart `dsh web` after installing, then open **Settings → Desktop Companion** in the DSH WebUI. To remove:

```sh
dsh plugin --profile web remove dsh-glance-plugin
```

### Automatic Plugin Refresh

On startup, if `dsh-glance-plugin` is already installed in your DSH `web` profile, `dsh-glance` compares its files against the bundled copy and automatically refreshes it via `dsh plugin --profile web add` when contents differ (provided `dsh --version` satisfies `engines.dsh`). It never installs the plugin behind your back if you haven't installed or have uninstalled it.

### Host Endpoints

All routes register through `ctx.connection.fetch.register` (enforcing DSH's Host/Origin fence and owner session cookie):
- `GET /api/dsh-glance/config` — Returns effective config, 30-field schema metadata, discovered desktop pets, and managed-assets status.
- `POST /api/dsh-glance/config` — Validates and atomically writes `config.toml` (`0600`), preserving unknown keys/tables.
- `GET / POST /api/dsh-glance/pet-assets` — Checks download progress or starts downloading `dsh-pet@0.4.14` assets.
- `GET /api/dsh-glance/i18n` — Returns the localized message dictionary for the resolved locale.
- `webserver/entry-url` listener (DSH 0.3.0+) — Automatically writes valid launch URLs to `launch-url` (`0600`).

# Configuration & Plugin Reference

`bot-glance` stores its configuration in `${XDG_CONFIG_HOME:-~/.config}/bot-glance/config.toml` (the desktop app auto-creates it with defaults on first launch; the standalone `dsh-tui` reads its own `~/.config/dsh-tui/config.toml`). You can edit it directly, use the native settings center (`bot-glance --open-settings`, four pages), or adjust the 7 appearance fields in the slimmed `bot-glance` DSH appearance plugin.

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
| `opacity` | float (`0.90`, `0.0..=1.0`) | **Immediate** | Shell background opacity. When `inject_transparent_css = true`, the GTK window stays at `1.0` so text and controls stay crisp while the injected transparent shell CSS and shell marker hot-reload to match; when `inject_transparent_css = false`, it sets whole-window opacity directly. |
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
| `ds_bot_enabled` | bool (`false`) | **Immediate** | Bind the pet to a DS-Bot bot; the plugin then owns all context. The settings page shows this switch only when the current DSH profile has the `ds-bot` bundle installed, and hides `default_cwd` / `auto_new_session_secs` while it is on. While bound, the quick-prompt panel and the pet menu also hide their **New chat** action — DS-Bot manages sessions itself. Changing the binding reloads the bridge routing live; an unusable binding reports a clear error instead of silently starting a native session. **Not a gate for `bot-glance --tui`**: Workspace mode (the default) does not need DS-Bot at all; Bot mode needs a resolvable endpoint and token (see *Terminal UI*). |
| `ds_bot_id` | string (`""`) | **Immediate** | Bot id (or name) to bind; empty keeps the native session flow. The settings page presents DS Bot's bots as a dropdown (saving the bot id) with a refresh action and inline API errors; the list comes from `/api/bot-glance/ds-bot/bots` via the DS-Bot API. For `--tui`, this is the *preferred* bot: matched by exact `id`, then trimmed `name`; if absent the first bot is selected with a notice, and an empty value selects the first bot without a notice. |
| `ds_bot_endpoint` | string (`""`) | **Immediate** | DS-Bot API base URL (loopback `http://127.0.0.1`, `localhost`, or `[::1]` only, compared without a trailing `/`); empty auto-discovers from configured `dsh.home`, `$DSH_HOME`, then `~/.local/share/dsh`, `~/.dsh`, `~/.ds-bot` (`bot/api-endpoint.json`); `DS_BOT_API_ENDPOINT` is also honored (config value first, then env, then candidate homes). The DS-Bot API server is off by default — enable it in DS Bot Settings → Connect → API. |
| `ds_bot_token` | string (`""`) | **Immediate** | DS-Bot Bearer token; empty reads the `DS_BOT_API_TOKEN` environment variable. Create an access token in DS Bot Settings → Connect → API (required scopes: `read`, `message`; tool approvals also need the high-risk `approval` scope); the settings page keeps endpoint/token under Advanced settings. Never shown in logs, UI, or OSC output. |
| `[pet.positions.<id>]` | `x`, `y` (`-32768..=32768`) | Restart / Reload | Persisted logical coordinates per pet instance. |

### `[theme]` — DSH Main-UI Colors

| Key | Type & Default | Effective | Notes |
| :--- | :--- | :--- | :--- |
| `palette` | `"dsh"` \| `"onedark"` \| `"nord"` \| `"solarized-dark"` \| `"solarized-light"` \| `"gruvbox-dark"` \| `"gruvbox-light"` \| `"github"` \| `"default-dark"` \| `"default-light"` \| `"custom"` (`"dsh"`) | **Instant** (DSH WebUI, DS Bot) | `"dsh"` keeps DSH's own colors. Any other value remaps the scheme onto DSH's `--dsw-static-*` palette and publishes the scheme's slots as `--base00..--base17`, through DSH's official `ctx.theme.overrideTokens` layer; previewed and saved as you pick. The DS Bot interface follows the same scheme (see "DS Bot" below). |
| `variant` | `"base24"` \| `"base16"` (`"base24"`) | **Instant** (DSH WebUI) | `base24` also uses `base10/11` (two backgrounds deeper than `base00`) and `base12..17` (bright accent variants, used in dark mode for dark schemes). `base16` uses only the classic 16 colors. In the settings page it is the `BASE24` / `BASE16` badge on the selected scheme card — click to switch. Schemes that ship only 16 colors (the 16-color presets, or a custom array of 16) produce the same colors either way, so their badge is read-only. |
| `custom_colors` | string (`""`) | **Instant** (DSH WebUI) | JSON array of 16 or 24 CSS colors ordered from `base00` to `base17`, used only when `palette = "custom"`; a 16-color array is completed with the base24 fallback table; empty is valid. |

> How the remap works: every DSH gray step is matched by luminance onto the scheme's gray ramp, and each DSH accent step keeps its blend ratio against its main color while taking the scheme's accent, precomputed into static hex/rgba values (zero runtime `color-mix()` overhead). Both a light and a dark value are handed to DSH, which swaps them when the color scheme changes. When running inside the `bot-glance` shell (`window.__botGlanceShell`), the plugin also registers a `bot-glance:shell` performance layer that makes full Settings panels full-bleed with the window's theme & blur while keeping compact dialogs/menus crisp. Preset colors come from the [tinted-theming schemes](https://github.com/tinted-theming/schemes) repository.
>
> Theme coverage: the DSH WebUI follows the palette immediately. The native GTK companion (badge / pet / windows) keeps its system theme and does **not** follow these colors yet — the three surfaces are not guaranteed to match exactly in this release.
>
> DS Bot: when the `ds-bot` bundle is installed, its theme is taken over so the whole UI stays on one scheme. The scheme is registered over DS Bot's built-in themes through its public `window.dshBot` registry, and its own color settings (theme grid, accent picker and the "Colors" section) are hidden behind a one-line note with a button that jumps to this page. Fonts, font size, density, window background, message layout and animations stay untouched. `"dsh"` restores DS Bot's stock DeepSeek look. The mapping is fixed: the light UI takes background, sidebar, bubble and card from the bright end of the gray ramp and uses the darkest step as text; the dark UI takes them from the dark end and uses the brightest step as text; the user's bubble always takes the same step as the text color, with its label in the opposite step; the accent is base13 (its bright variant for dark schemes in Base24). An accent you picked by hand in DS Bot earlier is overridden too. Known limits: a self-made `my-*` theme that is selected in DS Bot bypasses the takeover — switch to any built-in theme; the hiding relies on DS Bot's `data-setting` / `data-tour` hooks and may need adjusting after a major DS Bot redesign; light/dark is still decided by DSH's appearance setting (DS Bot's web settings have no visible toggle of their own).

### `[ui]` — Interface Language

| Key | Type & Default | Effective | Notes |
| :--- | :--- | :--- | :--- |
| `language` | `"zh-CN"` \| `"en"` \| `"auto"` (`"zh-CN"`) | Restart (native UI, 3 options in the General page) / **Instant** (DSH settings page) | Display language across native UI, CLI prompts and the DSH appearance plugin. `UiConfig::default()` keeps `zh-CN`. |

### `[backends]` — Multi-backend Runtime

| Key | Type & Default | Effective | Notes |
| :--- | :--- | :--- | :--- |
| `default_backend` | `""` \| `"dsh"` \| `"alma"` (`""`) | Immediate after reload | Preferred backend for Quick Prompt when no Bot is pinned; empty follows the most recently active / connected backend. |
| `default_bot_id` | string (`""`) | Immediate after reload | Optional default Bot id for the default backend. |
| `backends.dsh.enabled` | bool (`false`) | Immediate after reload | Enables the DSH backend, its bridge, the DSH main-window entry (only when compiled with `dsh-webview`) and the bundled DSH plugins. Connection details stay in `[dsh]`. |
| `backends.alma.enabled` | bool (`false`) | Immediate after reload | Enables the Alma backend, its WebSocket/Unix-socket listeners and the bundled Alma plugin. |
| `backends.alma.url` | loopback `http://` URL (`"http://127.0.0.1:23001/"`) | Immediate after reload | Only `127.0.0.1`, `localhost` or `[::1]`; no credentials/query/fragment; trailing slash is normalized. |

Native settings saves use `Config::save_full`, preserving unknown sections and existing positions; the DSH and Alma plugin hot switches write these keys.

### Hot Reload Behavior

`bot-glance` watches `${XDG_CONFIG_HOME:-~/.config}/bot-glance` for atomic config replacements (`configuration reloaded`). Invalid edits log an error and keep the active configuration intact. Values marked **Immediate** above apply live; pet selection/position edits can also be reloaded via the pet's right-click **Reload config** menu item. Native settings saves use `Config::save_full` and preserve unknown sections/positions.

The DSH settings page saves every change on its own — there is no save button. Switches, choices and scheme cards are written at once; sliders, color swatches and text inputs are written once you stop (400–500 ms). A save still in flight is never overlapped by a second one, and the title shows only *Saving…* / *Saved* / the failure reason.

## Interface Language & Locale Resolution

Resolution precedence (highest to lowest):

1. `BOT_GLANCE_LANG` environment variable (`"zh-CN"`, `"en"`, or `"auto"`; unrecognized values log a warning and fall through).
2. `[ui].language` in `config.toml` (missing/legacy configs default to `"zh-CN"`).
3. Automatic detection (only when the active setting is `"auto"`):
   - **Native Rust UI**: checks `LC_ALL` → `LC_MESSAGES` → `LANG` → colon-separated `LANGUAGE`.
   - **DSH settings plugin**: checks `X-Bot-Glance-Locale` (from `navigator.languages` / `navigator.language`) → `Accept-Language` → host process `LC_ALL` / `LC_MESSAGES` / `LANG` / `LANGUAGE`.
4. Fallback: `"zh-CN"`.

Machine-readable diagnostic output (`bot-glance --status` and debug heartbeats) stays in English regardless of `ui.language` (embedded failure reasons follow the active locale and remain token-redacted).

## Terminal UI (`dsh-tui`) & DS-Bot Local API

The TUI is now the standalone top-level project [`apps/agents/dsh-tui/`](../../apps/agents/dsh-tui/README.md). It owns its namespace (`~/.config/dsh-tui`, `DSH_TUI_LANG`, `DSH_TUI_THEME`, `DSH_TUI_PROGRAM_STATUS`, OSC 7501 `app=dsh-tui`) and its own docs: [`docs/dsh-tui/GUIDE.md`](../dsh-tui/GUIDE.md), [`docs/dsh-tui/SPEC.md`](../dsh-tui/SPEC.md) and [`docs/dsh-tui/RELEASE.md`](../dsh-tui/RELEASE.md). `bot-glance` no longer accepts `--tui` and no longer reads `BOT_GLANCE_PROGRAM_STATUS` or ships TUI dependencies/i18n.

The DS-Bot local API remains available to the native DS-Bot backend and to `dsh-tui` Bot mode. It is **off by default**; in DS Bot open **Settings → Connection → API**, enable the local API and create an access token. Send `Authorization: Bearer <token>` on every `/v1/*` call; the token never goes in a URL, log, UI or OSC output. Scopes:

| Scope | Used for |
| :--- | :--- |
| `read` | Bot list (`GET /v1/bots`), bot history (`GET /v1/bots/{id}/messages`), run lookup and event-stream resume. `GET /v1/health` only needs a valid Bearer token. |
| `message` | Sending streamed messages (`POST /v1/bots/{id}/messages`), cancelling a run (`POST /v1/runs/{id}/cancel`), and answering questions (`POST /v1/runs/{id}/respond`); it also satisfies DS-Bot's `card:respond` check. |
| `approval` | Additional **high-risk** scope required by the server for answering approval actions through `respond`. |

A missing scope returns 403 `api/scope-required`; other API errors are mapped without pretending success (401 invalid/expired token, 403 forbidden/token paused, 404 missing, 409 stale action, 400 invalid, 429 rate limited, 503 read-only, 5xx/network/protocol errors), and server text is token-redacted before display. In the desktop app, DS-Bot is configured through `pet.ds_bot_enabled` / `pet.ds_bot_id` / `pet.ds_bot_endpoint` / `pet.ds_bot_token` and the native **Assistant & Interaction** settings page. The full Bot-mode API behavior, keys, exit codes and limitations live in [`docs/dsh-tui/SPEC.md`](../dsh-tui/SPEC.md) and [`docs/dsh-tui/GUIDE.md`](../dsh-tui/GUIDE.md).
## DSH Settings Plugin (`plugins/bot-glance-dsh-plugin/`)

The DSH plugin is the slimmed appearance plugin: pure ESM/browser JavaScript with zero build steps or third-party dependencies. It exposes only the 7 appearance fields (`main_window.opacity/blur/blur_radius/inject_transparent_css`, `theme.palette/variant/custom_colors`) plus `launch-url` sync; pets, language, asset download and backend settings live in the native settings center (`bot-glance --open-settings`). Its settings page appears as **bot-glance** in DSH Settings.

### Installing Manually

You can install it from the onboarding wizard or via `dsh plugin`:

```sh
# From a source checkout:
dsh plugin --profile web add file:/path/to/bot-glance/plugins/bot-glance-dsh-plugin

# From a Guix package build or installed profile:
dsh plugin --profile web add file:$(guix build -L "$(git rev-parse --show-toplevel)/modules" -e "(@@ (monorepo packages bot-glance) bot-glance)")/share/bot-glance/plugin
dsh plugin --profile web add file:$HOME/.guix-profile/share/bot-glance/plugin
```

Restart `dsh web` after installing, then open **Settings → bot-glance** in the DSH WebUI. To remove:

```sh
dsh plugin --profile web remove bot-glance-dsh-plugin
```

### Automatic Plugin Refresh

On startup, if `bot-glance-dsh-plugin` is already installed in your DSH `web` profile, `bot-glance` compares its files against the bundled copy and automatically refreshes it via `dsh plugin --profile web add` when contents differ (provided `dsh --version` satisfies `engines.dsh`). When the companion `bot-glance-dsbot-plugin` is installed too, it is refreshed the same way. It never installs either plugin behind your back if you haven't installed or have uninstalled it. The `bot-glance-alma-plugin` is managed separately by `AlmaBackend::enable_backend()` through the local Alma API.

### Host Endpoints

All routes register through `ctx.connection.fetch.register` (enforcing DSH's Host/Origin fence and owner session cookie):
- `GET /api/bot-glance/config` — Returns the effective 7 appearance fields and schema metadata (`schemaEntries()`), leaving unknown sections untouched.
- `POST /api/bot-glance/config` — Validates and atomically writes the appearance fields into `config.toml` (`0600`), preserving unknown keys/tables.
- `GET /api/bot-glance/i18n` — Returns the localized message dictionary for the resolved locale.
- `webserver/entry-url` listener (DSH 0.3.0+) — Automatically writes valid launch URLs to `launch-url` (`0600`).

The former `/api/bot-glance/pet-assets` route and the 35-field schema are removed; asset download is now native Rust in the settings center.

## Alma Bridge Plugin (`plugins/bot-glance-alma-plugin/`)

`plugins/bot-glance-alma-plugin/` is a zero-third-party-dependency Alma plugin (`manifest.json` + `main.ts`, run by Alma's bundled Bun). `AlmaBackend::enable_backend()` installs/enables/refreshes it through the local Alma API. It exposes the `pet_notify` and `pet_express` tools and maps them to core `PetAction::{Say, Emote, Remind}`, subscribes to chat/thread/tool lifecycle events and pushes redacted status/pet directives to bot-glance over the local Unix socket (`$XDG_RUNTIME_DIR/bot-glance-alma.sock`, `0600`). Guix and package builds install it under `share/bot-glance/alma-plugin/`; source checkouts use `plugins/bot-glance-alma-plugin/`. Alma does not provide approvals/questions; cancelling a run uses WS `stop_generation`; `activate_thread` only activates the thread and shows a hint to switch to Alma (no faked desktop focus).

## DS Bot Adapter Plugin (`plugins/bot-glance-dsbot-plugin/`)

The second bundled DSH plugin is pure browser-side ESM with zero build steps or third-party dependencies; its host entry (`lib/index.js`) only registers the package and registers no routes or services. Its client entry (`lib/client.js`) activates only inside the `bot-glance` shell (`window.__botGlanceShell`). It keeps the current page visible behind DS Bot 0.4.16's settings-intent search, lets the full settings sheet fill the window, and tints the DS Bot left column to the same frosted-glass level as `main_window.opacity`. Guix, `.deb`, `.rpm`, and AppImage builds install it under `share/bot-glance/dsbot-plugin/`; install it manually with `dsh plugin --profile web add file:<...>/dsbot-plugin` (source checkout: `plugins/bot-glance-dsbot-plugin`). `just test-plugin` runs its tests.

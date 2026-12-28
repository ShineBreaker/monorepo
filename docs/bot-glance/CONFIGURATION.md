# Configuration & Plugin Reference

`bot-glance` stores its configuration in `${XDG_CONFIG_HOME:-~/.config}/bot-glance/config.toml` (the desktop app auto-creates it with defaults on first launch; the standalone `dsh-tui` reads its own `~/.config/dsh-tui/config.toml`). You can edit it directly or use the native settings center (`bot-glance --open-settings`, four pages). DSH workspace appearance is configured in the separate `dsh-glance` project.

## `config.toml` Reference

### `[dsh]` — DSH Service Connection

| Key | Type & Default | Effective | Notes |
| :--- | :--- | :--- | :--- |
| `url` | string (`"http://127.0.0.1:3080/"`) | Restart | HTTP/HTTPS base URL (no userinfo or `#fragment`). Overridden by `DSH_URL`. |
| `home` | string (`"~/.dsh"`) | Restart | DSH data directory (`~` expanded). Overridden by `DSH_HOME`. |
| `retry_max_attempts` | int (`5`) | Read-only | Fixed at 5 network retries. |
| `retry_step_secs` | int (`5`) | Read-only | Linear backoff step (`5s`, `10s`, `15s`, `20s`, `25s`). |

### `[main_window]` / `[theme]` — moved to `dsh-glance`

The WebKit workspace window and its appearance configuration moved to the standalone `dsh-glance` project (`~/.config/dsh-glance/config.toml`). `bot-glance` no longer reads these sections; existing files are preserved as unknown sections on save. See `docs/dsh-glance/SPEC.md`.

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
| `enabled` | bool (`true`) | **Immediate** | Master switch for the desktop companion (`false` hides both pet and badge; kept in sync with `mode`). |
| `mode` | `"pet"` \| `"badge"` \| `"hidden"` (`"pet"`) | **Immediate** | Companion presentation mode: native pet (falls back to badge when assets are missing), minimal floating badge, or hidden (tray only). |
| `selected` | string (`""`) | **Immediate** | Optional pet ID; empty shows all desktop-visible pets. |
| `assets_dir` | string (`""`) | **Immediate** | Explicit directory with `config.jsonc` & `webm/` (absolute or `~`); empty auto-detects. |
| `layer` | `"overlay"` \| `"top"` (`"overlay"`) | **Immediate** | Wayland layer-shell layer for the pet window. |
| `default_cwd` | string (`""`) | **Immediate** | Default working directory for new DSH sessions (absolute or `~`); empty keeps current behavior. |
| `auto_new_session_secs` | int (`3600`, `1..=86400`) | **Immediate** | Idle seconds before a DSH session is rotated to a new one. |
| `ds_bot_enabled` | bool (`false`) | **Immediate** | Bind DSH Quick Prompts to a DS-Bot bot; managed automatically when choosing a DSH bot in the native Settings Center (**Backends & Plugins**) or Quick Prompt dropdown. The terminal client and OSC 7501 program status now live in the standalone `dsh-tui` project (see [`docs/dsh-tui/`](../dsh-tui/SPEC.md)). |
| `ds_bot_id` | string (`""`) | **Immediate** | Bot id (or name) to bind; empty keeps the native DSH workspace flow. Populated from the live bot list in **Backends & Plugins** and Quick Prompt's bot switcher dropdown. |
| `ds_bot_endpoint` | string (`""`) | **Immediate** | DS-Bot API base URL (loopback `http://127.0.0.1`, `localhost`, or `[::1]` only, compared without a trailing `/`); empty auto-discovers from configured `dsh.home`, `$DSH_HOME`, then `~/.local/share/dsh`, `~/.dsh`, `~/.ds-bot` (`bot/api-endpoint.json`); `DS_BOT_API_ENDPOINT` is also honored (config value first, then env, then candidate homes). Configurable in DSH → **Connection & advanced**. |
| `ds_bot_token` | string (`""`) | **Immediate** | DS-Bot Bearer token; empty reads the `DS_BOT_API_TOKEN` environment variable. Configurable (masked) in DSH → **Connection & advanced** and never shown in logs or plain text UI. |
| `[pet.positions.<id>]` | `x`, `y` (`-32768..=32768`) | Restart / Reload | Persisted logical coordinates per pet instance. |

### Historical `[theme]` Reference — owned by dsh-glance

bot-glance does not load or edit this section. The following legacy schema summary is not an authoritative configuration reference; use docs/dsh-glance/CONFIGURATION.md for the live schema.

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
| `language` | `"zh-CN"` \| `"en"` \| `"auto"` (`"zh-CN"`) | Restart (native UI, 3 options in the General page) | Display language across native UI and CLI prompts. `UiConfig::default()` keeps `zh-CN`. |

### `[backends]` — Multi-backend Runtime

| Key | Type & Default | Effective | Notes |
| :--- | :--- | :--- | :--- |
| `default_backend` | `""` or a canonical registered backend id (`""`) | Immediate after reload | Preferred backend for Quick Prompt when no Bot is pinned; empty follows the most recently active / connected backend. Built-ins are `dsh` and `alma`; extensions use lowercase kebab-case ids. |
| `default_bot_id` | string (`""`) | Immediate after reload | Optional default Bot id for the default backend. |
| `backends.dsh.enabled` | bool (`false`) | Immediate after reload | Enables the DSH backend and bridge. The external DSH frontend entry is available when the configured frontend is supported. DSH UI plugins belong to dsh-glance. Connection details stay in `[dsh]`. |
| `backends.alma.enabled` | bool (`false`) | Immediate after reload | Enables the Alma backend, its WebSocket/Unix-socket listeners and the bundled Alma plugin. |
| `backends.alma.url` | loopback `http://` URL (`"http://127.0.0.1:23001/"`) | Immediate after reload | Only `127.0.0.1`, `localhost` or `[::1]`; no credentials/query/fragment; trailing slash is normalized. |
| `backends.<id>` | table (`enabled = false`) | Immediate after reload | Extension backends use a lowercase ASCII kebab-case id of at most 32 bytes. `enabled` is common; other keys are retained for adapter configuration. Built-in ids are reserved. |

Native settings saves use `Config::save_full`, preserving unknown sections and existing positions. Each registered adapter owns a `BackendConfigSchema` describing its fields, types, required/default values and supported constraints; the shared API validator normalizes defaults, validates known values and preserves unknown keys. The application owns the common `enabled` flag. `BackendsConfig::adapter_values` passes the remaining table to the registered adapter for validation. A disabled default backend cannot receive an automatic Quick Prompt. Extension tables round-trip, but dynamic adapter discovery and generic extension settings UI are not implemented.

### Hot Reload Behavior

`bot-glance` watches `${XDG_CONFIG_HOME:-~/.config}/bot-glance` for atomic config replacements (`configuration reloaded`). Invalid edits log an error and keep the active configuration intact. Values marked **Immediate** above apply live; pet selection/position edits can also be reloaded via the pet's right-click **Reload config** menu item. Native settings saves use `Config::save_full` and preserve unknown sections/positions.



## Interface Language & Locale Resolution

Resolution precedence (highest to lowest):

1. `BOT_GLANCE_LANG` environment variable (`"zh-CN"`, `"en"`, or `"auto"`; unrecognized values log a warning and fall through).
2. `[ui].language` in `config.toml` (missing/legacy configs default to `"zh-CN"`).
3. Automatic detection (only when the active setting is `"auto"`):
   - **Native Rust UI**: checks `LC_ALL` → `LC_MESSAGES` → `LANG` → colon-separated `LANGUAGE`.
   - DSH frontend locale selection is owned by dsh-glance and documented there.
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
## Historical DSH Settings Plugin (moved to dsh-glance)

The DSH appearance and DS-Bot UI plugins moved to the standalone dsh-glance project. Bot-glance only bundles the Alma plugin. The procedures and endpoint details in this historical section must not be used for current installations; see docs/dsh-glance/CONFIGURATION.md.

### Installing Manually

Former installation examples (historical only):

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

`plugins/bot-glance-alma-plugin/` is a zero-third-party-dependency Alma plugin (`manifest.json` + `main.ts`, run by Alma's bundled Bun). `AlmaBackend::enable_backend()` installs/enables/refreshes it through the local Alma API. It exposes the `pet_notify` and `pet_express` tools and maps them to core `PetAction::{Say, Emote, Remind}`, subscribes to chat/thread/tool lifecycle events and pushes redacted status/pet directives to bot-glance over the local Unix socket (`$XDG_RUNTIME_DIR/bot-glance-alma.sock`, `0600`). Guix and package builds install it under `share/bot-glance/alma-plugin/`; source checkouts use `plugins/bot-glance-alma-plugin/`. Alma does not provide approvals/questions; cancelling a run uses WS `stop_generation`; opening an Alma thread from bot-glance uses the registered `alma://thread/<id>` deep link to raise the Alma window on that conversation (no faked desktop focus).

## Historical DS Bot UI Plugin (moved to dsh-glance)

The second bundled DSH plugin is pure browser-side ESM with zero build steps or third-party dependencies; its host entry (`lib/index.js`) only registers the package and registers no routes or services. Its client entry (`lib/client.js`) activates only inside the `bot-glance` shell (`window.__botGlanceShell`). It keeps the current page visible behind DS Bot 0.4.16's settings-intent search, lets the full settings sheet fill the window, and tints the DS Bot left column to the same frosted-glass level as `main_window.opacity`. Guix, `.deb`, `.rpm`, and AppImage builds install it under `share/bot-glance/dsbot-plugin/`; install it manually with `dsh plugin --profile web add file:<...>/dsbot-plugin` (source checkout: `plugins/bot-glance-dsbot-plugin`). `just test-plugin` runs its tests.

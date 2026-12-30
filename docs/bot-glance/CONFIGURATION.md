# Configuration & Plugin Reference

`bot-glance` stores its configuration in `${XDG_CONFIG_HOME:-~/.config}/bot-glance/config.toml` (the desktop app auto-creates it with defaults on first launch; the standalone `dsh-tui` reads its own `~/.config/dsh-tui/config.toml`). You can edit it directly or use the native settings center (`bot-glance --open-settings`, five pages plus embedded Petdex and Portrait subviews). Each DSH frontend owns its window appearance.

## `config.toml` Reference

### `[dsh]` — DSH Service Connection & Frontend

| Key | Type & Default | Effective | Notes |
| :--- | :--- | :--- | :--- |
| `url` | string (`"http://127.0.0.1:3080/"`) | Immediate after reload | HTTP/HTTPS base URL (no userinfo or `#fragment`). Overridden by `DSH_URL`. |
| `home` | string (`"~/.dsh"`) | Immediate after reload | DSH data directory (`~` expanded). Overridden by `DSH_HOME`. |
| `frontend` | string (`"deepseek-harness-desktop"`) | Next open after reload | **General → DSH frontend**. The official `deepseek-harness` executable receives `dsh://open` only. Select `"dsh-glance"` for `dsh://session/<id>` navigation. Explicit settings survive upgrades. |
| `open_on_startup` | bool (`false`) | Next start | Open the selected frontend when the daemon starts with the DSH backend enabled. |
| `plugin_profile` | string (`"desktop"`) | Immediate after reload | **Connections → Advanced → Plugin install profile**. Profile where the bundled DSH plugin is detected, installed, resynced and uninstalled. DeepSeek Harness Desktop uses the reserved `desktop` profile; `dsh web` uses `web`. `desktop` automatically uses the CLI bundled with DeepSeek Harness Desktop; other profiles use `dsh` on `PATH`. Names cannot be empty, start or end with whitespace, be `.`, `..`, `node_modules`, or contain path separators. Explicit values survive upgrades. |
| `retry_max_attempts` | int (`5`) | Read-only | Fixed at 5 network retries. |
| `retry_step_secs` | int (`5`) | Read-only | Linear backoff step (`5s`, `10s`, `15s`, `20s`, `25s`). |

The daemon starts the selected executable directly, independently of the system `dsh://` handler. If it is not on `PATH`, set `DEEPSEEK_HARNESS_BIN` (Desktop) or `DSH_GLANCE_BIN` (dsh-glance) to the executable path in the daemon's environment. Do not include arguments. To follow the current default on upgrade, omit `frontend` from `[dsh]`.

To follow the current plugin-profile default on upgrade, omit `plugin_profile` from `[dsh]`; explicit values such as `web` are preserved. Quit DeepSeek Harness Desktop before bot-glance installs or updates a plugin in its reserved `desktop` profile, then reopen it. Changing `plugin_profile` reloads the DSH backend and re-detects the plugin state; it does not install the plugin by itself.

### `[main_window]` / `[theme]` — moved to `dsh-glance`

The WebKit workspace window and its appearance configuration moved to the standalone `dsh-glance` project (`~/.config/dsh-glance/config.toml`). `bot-glance` no longer reads these sections; existing files are preserved as unknown sections on save. See [DSH frontend configuration and plugin ownership](../dsh-glance/SPEC.md).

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
| `balance_enabled` | bool (`true`) | **Immediate** | Show the lowest remaining Magpie quota window in the pet bubble and refresh it periodically (disabled hides the **Check balance** menu item). |
| `magpie_url` | string (`""`) | **Immediate** | Magpie API base URL (loopback `http://127.0.0.1`, `localhost`, or `[::1]` only, without credentials); empty uses `http://127.0.0.1:3425`. |
| `[pet.positions.<id>]` | `x`, `y` (`-32768..=32768`) | Restart / Reload | Persisted logical coordinates per pet instance. |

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
| `backends.alma.enabled` | bool (`false`) | Immediate after reload | Starts Alma event listeners. Use the settings center to install or enable its bundled plugin; editing this flag does not install plugins. |
| `backends.alma.url` | loopback `http://` URL (`"http://127.0.0.1:23001/"`) | Immediate after reload | Only `127.0.0.1`, `localhost` or `[::1]`; no credentials/query/fragment; trailing slash is normalized. |
| `backends.<id>` | table (`enabled = false`) | Immediate after reload | Extension backends use a lowercase ASCII kebab-case id of at most 32 bytes. `enabled` is common; other keys are retained for adapter configuration. Built-in ids are reserved. |

Native settings saves use `Config::save_full`, preserving unknown sections and existing positions. Each registered adapter owns a `BackendConfigSchema` describing its fields, types, required/default values and supported constraints; the shared API validator normalizes defaults, validates known values and preserves unknown keys. The application owns the common `enabled` flag. `BackendsConfig::adapter_values` passes the remaining table to the registered adapter for validation. A disabled default backend cannot receive an automatic Quick Prompt. Extension tables round-trip, but dynamic adapter discovery and generic extension settings UI are not implemented.

### Hot Reload Behavior

`bot-glance` watches `${XDG_CONFIG_HOME:-~/.config}/bot-glance` for atomic config replacements (`configuration reloaded`). Invalid edits log an error and keep the active configuration intact. Values marked **Immediate** above apply live; pet selection/position edits can also be reloaded via the pet's right-click **Reload config** menu item. Saving settings follows the same reload path. Changing connection inputs rebuilds the registry before replacing active adapters. Switching an enabled flag starts or stops the corresponding stream without rebuilding unrelated adapters; unregistered tables are inert.

## Interface Language & Locale Resolution

Resolution precedence (highest to lowest):

1. `BOT_GLANCE_LANG` environment variable (`"zh-CN"`, `"en"`, or `"auto"`; unrecognized values log a warning and fall through).
2. `[ui].language` in `config.toml` (missing/legacy configs default to `"zh-CN"`).
3. Automatic detection (only when the active setting is `"auto"`):
   - **Native Rust UI**: checks `LC_ALL` → `LC_MESSAGES` → `LANG` → colon-separated `LANGUAGE`.
   - Each external DSH frontend manages its own locale.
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

A missing scope returns 403 `api/scope-required`; other API errors are mapped without pretending success (401 invalid/expired token, 403 forbidden/token paused, 404 missing, 409 stale action, 400 invalid, 429 rate limited, 503 read-only, 5xx/network/protocol errors), and server text is token-redacted before display. In the desktop app, DS-Bot is configured through `pet.ds_bot_enabled` / `pet.ds_bot_id` / `pet.ds_bot_endpoint` / `pet.ds_bot_token` and the native **Backends & Plugins** settings page. The full Bot-mode API behavior, keys, exit codes and limitations live in [`docs/dsh-tui/SPEC.md`](../dsh-tui/SPEC.md) and [`docs/dsh-tui/GUIDE.md`](../dsh-tui/GUIDE.md).

## Alma Bridge Plugin (`plugins/bot-glance-alma-plugin/`)

`plugins/bot-glance-alma-plugin/` is a zero-third-party-dependency Alma plugin (`manifest.json` + `main.ts` + `driver-client.mjs`, run by Alma's bundled Bun). `AlmaBackend::enable_backend()` installs/enables/refreshes it through the local Alma API. It exposes the `pet_notify` / `pet_express` / `pet_toast` tools, maps them to the unified driver protocol (`say` / `express` / `notify`, see [DRIVER.md](DRIVER.md)), subscribes to chat/thread/tool lifecycle events and pushes redacted `work_status` updates to the single application-level driver socket (`$XDG_RUNTIME_DIR/bot-glance.sock`, `0600`; `BOT_GLANCE_SOCKET` overrides the path). Guix and package builds install it under `share/bot-glance/alma-plugin/`; source checkouts use `plugins/bot-glance-alma-plugin/`. Alma does not provide approvals/questions; cancelling a run uses WS `stop_generation`; opening an Alma thread from bot-glance uses the registered `alma://thread/<id>` deep link to raise the Alma window on that conversation (no faked desktop focus).

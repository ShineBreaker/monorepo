# Configuration & Plugin Reference

`bot-glance` stores its configuration in `${XDG_CONFIG_HOME:-~/.config}/bot-glance/config.toml` (the desktop GUI auto-creates it with defaults on first launch; `bot-glance --tui` only reads an existing file and never creates or writes one — see *Terminal UI* below). You can edit it directly or use the **Desktop Companion** panel inside DSH Settings.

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
| `language` | `"zh-CN"` \| `"en"` \| `"auto"` (`"zh-CN"`) | Restart (native UI and `--tui`) / **Instant** (settings page) | Display language across native UI, CLI prompts, TUI, and the DSH settings plugin. |

### Hot Reload Behavior

`bot-glance` watches `${XDG_CONFIG_HOME:-~/.config}/bot-glance` for atomic config replacements (`configuration reloaded`). Invalid edits log an error and keep the active configuration intact. Values marked **Immediate** above apply live; pet selection/position edits can also be reloaded via the pet's right-click **Reload config** menu item. `bot-glance --tui` reads `config.toml` once at startup and does **not** hot-reload configuration or `ui.language`; changes apply when the TUI is reopened.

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

## Terminal UI (`--tui`) & DS-Bot Local API

`bot-glance --tui [DIR]` is the foreground terminal form of the same binary. It starts in **Workspace mode**, connecting to the local `dsh web` through the native DSH client with the current directory (or `DIR`) as the workspace and an opencode-layout home/conversation UI with bot-glance's own 6-line ASCII-art logo, a bottom-left `Chat / Bot` toggle mirrored by the bottom-right version number, and a clickable footer mode chip in session/Bot views; `Ctrl+T` or the toggle/chip switches to **Bot mode**, which talks to the DS-Bot local API. It runs before GTK/WebKit initialization (so it needs no `DISPLAY`/`WAYLAND_DISPLAY` and can coexist with the desktop daemon), and adds **no new configuration keys**. It reuses the existing fields below:

| Field / source | TUI behavior |
| :--- | :--- |
| `pet.ds_bot_endpoint` | Explicit endpoint (loopback `http://` only; `127.0.0.1`, `localhost`, `[::1]`). If empty, `DS_BOT_API_ENDPOINT` is used; if that is empty, candidate DSH homes are searched in order: `dsh.home`, non-empty `DSH_HOME`, `$HOME/.local/share/dsh`, `$HOME/.dsh`, `$HOME/.ds-bot` for `bot/api-endpoint.json`. A trailing `/` is normalized away. |
| `pet.ds_bot_token` | Explicit Bearer token. If empty, the token environment variable (`src/ds_bot.rs::TOKEN_ENV`) is used. Missing or invalid endpoints/tokens affect **Bot mode only** (a localized config-error page with a clickable mode chip back to Workspace); they do not block Workspace startup, and Bot mode never falls back silently to native DSH sessions. |
| `pet.ds_bot_enabled` | **Not a gate for TUI.** This switch only binds the desktop pet's quick prompts to DS-Bot; Workspace mode works without DS-Bot, and Bot mode works whenever an endpoint and token resolve (including environment-variable-only configuration). |
| `pet.ds_bot_id` | Preferred bot: matched by exact `id`, then trimmed `name`; if not found, the first bot is selected with a notice. Empty selects the first bot without a notice. |
| `dsh.url` / DSH credentials | Workspace mode reuses the native DSH connection: a recent DSH launch URL overrides `dsh.url` as the base; saved launch-url/session credentials are read from the existing bot-glance config directory, exchange/validation is performed when needed, and TUI never writes a new cookie back to disk. Missing/invalid DSH credentials show a retryable Workspace error page (`F5`/click Retry); Workspace mode works even when DS-Bot binding is invalid. |
| `dsh.home` | First candidate DSH home for `bot/api-endpoint.json` discovery; `DSH_HOME` and `HOME` overrides apply when present. |
| `ui.language` | Applies to TUI (restart / reopen; TUI does not hot-reload configuration). `BOT_GLANCE_LANG` keeps the same highest precedence as for the GUI. |

### Enabling the DS-Bot Local API and token scopes (Bot mode)

The DS-Bot API server is **off by default** and is only needed for Bot mode. In DS Bot open **Settings → Connection → API**, enable the local API, and create an access token. The TUI sends `Authorization: Bearer <token>` on every `/v1/*` call (the token never goes in a URL, log, UI, or OSC output). Required scopes:

| Scope | Used for |
| :--- | :--- |
| `read` | Bot list (`GET /v1/bots`), bot history (`GET /v1/bots/{id}/messages`), run lookup (`GET /v1/runs/{id}`), and event-stream resume (`GET /v1/runs/{id}/events`). `GET /v1/health` only needs a valid Bearer token. |
| `message` | Sending streamed messages (`POST /v1/bots/{id}/messages`), cancelling a run (`POST /v1/runs/{id}/cancel`), and answering questions (`POST /v1/runs/{id}/respond`); it also satisfies DS-Bot's `card:respond` check. |
| `approval` | Additional **high-risk** scope required by the server for answering approval actions through `respond`. |

A missing scope returns 403 `api/scope-required`; the TUI shows a localized title and guidance pointing to DS Bot Settings → Connection → API. Other API errors are mapped without pretending success: 401 (invalid/expired/revoked token), 403 `api/token-paused` / `api/target-forbidden` / `api/action-not-permitted` / generic forbidden, 404 (bot/run missing), 409 stale action (`run/stale-action`, `run/not-waiting`), 400 `api/invalid`, 429 rate limited (guidance only — `DsBotApiError` does not carry `Retry-After` or a retry delay), 503 `bot/read-only`, other 5xx, network, protocol, and configuration/binding errors. Server error text is token-redacted before display.

### Read-only configuration and missing-file fallback

The TUI resolves configuration once at startup and is **read-only**:

- Configuration path unavailable (`None`, empty, or relative) → localized `Config(NoDir)` error.
- `config.toml` unreadable → `Config(Unreadable)`; malformed TOML, invalid URL/range, or other parse/validation errors → `Config(Invalid)` with **no** raw TOML source line, field value, or token shown; `pet.ds_bot_endpoint` out-of-range maps to the endpoint-invalid binding error without echoing the value.
- `config.toml` does not exist → the file and its directory are **not created or written**. The TUI derives a fallback `dsh.home` (`DSH_HOME` if non-empty, else `$HOME/.dsh` when `HOME` is absolute, else `~/.dsh`) and still resolves DS-Bot endpoint/token from `DS_BOT_API_ENDPOINT`, the token environment variable, and candidate DSH homes. On success it runs with a non-blocking localized `config.toml not found` notice and Workspace mode starts; DS-Bot binding failure is deferred to the Bot mode config-error page (with a mode chip back to Workspace). On fatal config errors (config path unavailable/unreadable/malformed TOML) Workspace shows a full-screen error page and Bot shows its config-error page. Neither the GUI's auto-created default file nor any other write is performed by `--tui`.
- Configuration and `ui.language` changes require reopening the TUI; there is no hot reload.

### Environment variables related to `--tui`

These are environment variables, not `config.toml` keys:

| Variable | Behavior |
| :--- | :--- |
| `BOT_GLANCE_PROGRAM_STATUS` | Controls Ghostty OSC 7501 program-status output. It is emitted only when stdout is an interactive TTY. Unset or an exact empty string `""` → **enabled** (default on). Other values are compared case-insensitively **without trimming**: exact `1`, `true`, `yes`, or `on` → enabled; anything else — including `0`, `false`, `no`, `off`, and values with leading/trailing whitespace such as `" yes "` — → **disabled**. No capability detection is performed; every report carries `app=bot-glance`; states are `idle`/`working`/`blocked`/`done`/`error` (blocked kinds `permission`/`question`/`auth`); TUI never sends `progress`; a normal/error/signal exit never sends `state=clear`, leaving `done`/`error` for the terminal/user. Sequences are written on the main event-loop thread after the ratatui frame is flushed; disabled or non-TTY runs write nothing. |
| `NO_COLOR` | When non-empty, disables terminal colors (semantic colors fall back to the default color, bold/reverse are kept). |
| `BOT_GLANCE_LANG` | Highest-precedence language override (`zh-CN`, `en`, `auto`), same as the GUI; `ui.language` takes effect on TUI reopen. |
| `DS_BOT_API_ENDPOINT` / token env (`TOKEN_ENV`) | Endpoint/token discovery sources as described above; a non-loopback endpoint or missing token is rejected with a localized error. |
| `DSH_HOME` / `HOME` | Candidate DSH homes for `bot/api-endpoint.json`; also used to derive the fallback home when `config.toml` is missing. |

### Invocation and exit codes

```sh
env -u DISPLAY -u WAYLAND_DISPLAY bot-glance --tui
env -u DISPLAY -u WAYLAND_DISPLAY bot-glance --tui ~/Projects/demo
```

- `--tui` must be the **first** argument; it accepts no second argument (current directory, straight to the opencode home without a workspace-add prompt) or one directory argument (expands `~`, resolves relative paths against the current directory, requires an existing directory, and asks whether to add an unregistered directory as a workspace; **No** files its sessions under **Unclassified**). Extra arguments, repeated `--tui`, empty/option-like directory, or invalid directory print a localized error and exit `2` before entering raw mode. Calls whose first argument is not `--tui` keep the existing CLI behavior (`--open-session --tui` still treats `--tui` as a session id).
- stdin and stdout must both be TTYs; otherwise a localized error is printed and the process exits `1` without entering raw mode or emitting OSC sequences.
- Exit codes: `0` normal exit (`Ctrl+Q` in normal idle state with no modal/Help/active run); `1` fatal startup configuration error (`Ctrl+Q` from the full-screen error state), non-TTY, or terminal init/render failure; `2` argument/directory error; `130` `Ctrl+C` (an active generation stops on the first press; the second press or idle exits)/SIGINT; `143` SIGTERM; panic uses Rust's default panic code with best-effort terminal restore (main-thread panic hook restores; background bridge panics are turned into events without disturbing the screen). All exit paths restore raw mode, leave the alternate screen, disable bracketed paste and mouse capture, pop keyboard-protocol enhancement flags, and send the cursor **Show** sequence; terminal restore runs before bridges are shut down. No `state=clear` is sent.
- `--tui` never initializes the global logger and never creates or modifies `config.toml` or DSH credentials. It runs alongside the single-instance desktop daemon and is not itself single-instance.

### API behavior and limitations

**Bot mode (DS-Bot API)**

- HTTP client behavior: JSON calls use a 15-second timeout; SSE calls have no total timeout, but reading a non-2xx error body is bounded by the same timeout. The TUI client disables redirects, uses a 5-second connect timeout, ignores proxy environment variables, and sends a `bot-glance/<version>` user agent. Catalog (`GET /v1/health` + `GET /v1/bots`) retries only network errors, 429, and 5xx up to 3 times at 1/2/4 seconds; 401/403/400/404/409 and protocol errors fail immediately. Broken streams query `GET /v1/runs/{id}` before every retry (including `needs_verification`, treated as a terminal failure with the server error shown) and resume up to 3 times at 300/800/1500 ms with `Last-Event-ID`, skipping replayed sequence numbers (`<runId>:<seq>`; `:final` is not sequence-skipped); a frame that fails to parse does not advance the cursor so it remains replayable.
- History requests use `limit=200` (client-side clamp `1..=200`; the server defaults to 60, clamps as well, and slices expanded items to the requested cap, so the max cap avoids dropping multi-block items) with the opaque cursor JSON `{part, beforeSeq?}` sent as the `cursor` query value. Older pages load via `PageUp` at the top; `Ctrl+L` reloads the first page only when no run is active and starts a fresh history epoch so older in-flight responses are dropped. Historical entries and the current live stream are merged using stable entry IDs, history keys that include the part scope/seq/role/sanitized text/time/within-page ordinal (same `seq` blocks and cross-part `seq` reuse are preserved), and role+text matching for the first page.
- DS-Bot's "session" is the long-lived conversation history owned by a bot. Bot mode shows that history and does not create, restore, or emulate a DSH native session; Workspace mode uses native DSH `session/*`, `workspace/*`, and `session/follow` APIs instead (see [SPEC §4.10](SPEC.md)).
- Bot limits: one active run at a time; sending, history reload (`Ctrl+L`), and `Tab`/`Shift+Tab` bot switching are restricted while a run is active (`Ctrl+X` cancels). No attachments/image upload (history attachment counts are shown only), no history search/edit/delete; chat input is multiline (`Shift+Enter`/`Ctrl+Enter`/`Alt+Enter`/`Ctrl+J` inserts a newline) while the modal custom answer stays single-line. Messages are rendered as Markdown (headings, bold/italic, lists, links, inline code, tables, highlighted code blocks; `mermaid` fences draw diagrams), while images stay text fallbacks and only the Mermaid diagram kinds listed in [SPEC §4.10](SPEC.md) are supported. `secret`, `browser_hold`, `view`, privacy/local approvals, and any `canRespondViaApi == false` action must be handled in the desktop, mobile, or web interface and are never answered or faked through the API; question answers are single-select and custom answers are subject to server validation (400 `api/invalid` is shown). Other bots only show active/idle derived from `GET /v1/bots` (`busy` / `activeTaskCount`); Bot mode does not poll `GET /v1/bots/{id}`.

**Workspace mode (native DSH) & shared UI**

- Workspace mode reuses the native DSH credentials/launch URL (read-only; no new cookie written), connects in a background thread with a single-thread Tokio runtime, loads `models/catalog` and `session/list`, and drives `$events`/`workspace/follow`/`session/follow` over `/api/remote.mux`. Sessions are grouped by workspace/`cwd` with an **Unclassified** group; explicit new directories prompt for `workspace/create`, declining leaves sessions unclassified. Home/create uses `session/create` → optional `session/selectModel` → `session/prompt` (`mode=queue`); `Ctrl+G` selects a model from catalog, `Ctrl+S` restores a session, `Ctrl+X` calls `session/cancel`, `Ctrl+L` reloads follow, `F5`/`Ctrl+R` refreshes or retries a failed connection. Approvals/questions respond via `$events/result` (`allowed-once`/`rejected` or `{answers:[{id,selected,custom}]}`). Slash commands: workspace input starting with `/` resolves local commands (`/resume` opens the session picker to restore a session, plus `/new`, `/model`, `/open [DIR]`, `/help`, `/quit`); with an active session, DSH command descriptors are loaded lazily via `commands/list`, known commands run through `commands/execute` with the result shown, and unknown `/...` text (including absolute paths) stays a normal prompt. A fixed status line above the prompt shows the current model/bot with `Generating…` while a run is active, or slash-command hints when the prompt begins with `/`; returning the transcript to the bottom resumes auto-follow.
- Shared UI: both modes support mouse (wheel scroll, sidebar/buttons/modals/caret clicks, scrim/backdrop dismiss), multiline prompt (with undo/redo, word ops, history, and `$EDITOR`), interactive `/` slash-command and `@` file-mention popups, `Ctrl+P` command palette, `Ctrl+X` leader chords (`Esc Esc` / `Ctrl+X Ctrl+X` cancel), Markdown rendering with an O(1) revision-keyed cache, and terminal resize; mouse capture is enabled on entry and disabled on every restore path (middle-click pastes the clipboard like `Ctrl+V`: text, file paths, or a clipboard image saved to a temporary file whose path is inserted). Workspace mode adds the opencode-layout home (own 6-line ASCII-art logo, 75-column prompt, footer, bottom-left Chat/Bot toggle symmetric with the bottom-right version), workspace sidebar, searchable model/session/directory/global-search/rename/workspace/approval/multi-select question modals, clickable mode toggles/chips plus the prompt model button, and the collapsed transcript (system prompts/context injections/thinking/tool calls folded into muted one-line rows; agent replies visible; code edits preview at most 5 diff lines; click any row/card to expand or collapse). Bot mode shows its left 24-column bot sidebar by default (`≥48` columns, or overlay drawer when narrower) with clickable expand/collapse buttons in the sidebar header and footer (`Ctrl+B`, `Ctrl+X b`, or `/sidebar`); Workspace mode docks its right 42-column sidebar above `120` columns and opens an overlay drawer on `≤120` columns. Workspace limitations: no attachments/images/file upload or drag-and-drop (clipboard images and file paths are inserted as text paths only), no custom agents, drag/double-click/right-click, custom themes beyond dark/light toggle, or custom model IDs; only `approval/request` and `user-questions/request` waterfalls are answered. See [SPEC §4.10](SPEC.md) for the complete contract and [GUIDE](GUIDE.md#terminal-ui---tui) for controls.

## DSH Settings Plugin (`plugins/bot-glance-dsh-plugin/`)

The settings plugin is pure ESM/browser JavaScript with zero build steps or third-party dependencies.

### Installing Manually

You can install it from the onboarding wizard or via `dsh plugin`:

```sh
# From a source checkout:
dsh plugin --profile web add file:/path/to/bot-glance/plugins/bot-glance-dsh-plugin

# From a Guix package build or installed profile:
dsh plugin --profile web add file:$(guix build -L "$(git rev-parse --show-toplevel)/modules" -e "(@@ (monorepo packages bot-glance) bot-glance)")/share/bot-glance/plugin
dsh plugin --profile web add file:$HOME/.guix-profile/share/bot-glance/plugin
```

Restart `dsh web` after installing, then open **Settings → Desktop Companion** in the DSH WebUI. To remove:

```sh
dsh plugin --profile web remove bot-glance-dsh-plugin
```

### Automatic Plugin Refresh

On startup, if `bot-glance-dsh-plugin` is already installed in your DSH `web` profile, `bot-glance` compares its files against the bundled copy and automatically refreshes it via `dsh plugin --profile web add` when contents differ (provided `dsh --version` satisfies `engines.dsh`). When the companion `bot-glance-dsbot-plugin` is installed too, it is refreshed the same way. It never installs either plugin behind your back if you haven't installed or have uninstalled it.

### Host Endpoints

All routes register through `ctx.connection.fetch.register` (enforcing DSH's Host/Origin fence and owner session cookie):
- `GET /api/bot-glance/config` — Returns effective config, 35-field schema metadata, discovered desktop pets, and managed-assets status.
- `POST /api/bot-glance/config` — Validates and atomically writes `config.toml` (`0600`), preserving unknown keys/tables.
- `GET / POST /api/bot-glance/pet-assets` — Checks download progress or starts downloading `dsh-pet@0.4.14` assets.
- `GET /api/bot-glance/i18n` — Returns the localized message dictionary for the resolved locale.
- `webserver/entry-url` listener (DSH 0.3.0+) — Automatically writes valid launch URLs to `launch-url` (`0600`).

## DS Bot Adapter Plugin (`plugins/bot-glance-dsbot-plugin/`)

The second bundled DSH plugin is pure browser-side ESM with zero build steps or third-party dependencies; its host entry (`lib/index.js`) only registers the package and registers no routes or services. Its client entry (`lib/client.js`) activates only inside the `bot-glance` shell (`window.__botGlanceShell`). It keeps the current page visible behind DS Bot 0.4.16's settings-intent search, lets the full settings sheet fill the window, and tints the DS Bot left column to the same frosted-glass level as `main_window.opacity`. Guix, `.deb`, `.rpm`, and AppImage builds install it under `share/bot-glance/dsbot-plugin/`; install it manually with `dsh plugin --profile web add file:<...>/dsbot-plugin` (source checkout: `plugins/bot-glance-dsbot-plugin`). `just test-plugin` runs its tests.

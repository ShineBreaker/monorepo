# Native Desktop Pet

When `pet.enabled = true` and valid pet assets are available, `bot-glance` automatically upgrades its floating badge into a native GTK4 + GStreamer desktop pet—no Electron, no browser overlay, and full interaction parity with the companion badge.

## Asset Sources & Discovery

`bot-glance` does **not** bundle or redistribute any pet artwork. At runtime, it locates assets in the following order:

1. **Explicit path (`pet.assets_dir`)**: If non-empty (must be absolute or start with `~`), reads only that directory. If invalid, falls back to the floating badge without searching further.
2. **Managed assets (`${XDG_DATA_HOME:-~/.local/share}/bot-glance/pet-assets`)**: Downloaded directly from npm (`dsh-pet@0.4.14` via jsDelivr) from the onboarding wizard or the native settings center (Pet & Appearance). Reads only the package's `config.jsonc` and `webm/` without applying legacy `dsh-pet` web-plugin `display` overrides.
3. **Existing `dsh-pet` installations**: Falls back to `$DSH_HOME/profiles/web/node_modules/dsh-pet/assets`, `desktop/...`, and sorted `$DSH_HOME/profiles/*/node_modules/dsh-pet/assets`.

### User Data Root & Pet Packs

- **User data root**: `DSH_PET_DATA_DIR` if set, otherwise `$DSH_HOME/dsh-pet`.
- **Main animation overrides**: `$DSH_HOME/dsh-pet/main-animation/webm/<name>.webm` takes priority over packaged `webm/`.
- **Pet packs**: `$DSH_HOME/dsh-pet/pet/<prefix>-config.json(c)` with flat per-pack animations under `$DSH_HOME/dsh-pet/pet/<prefix>-animation/<name>.webm` (no `webm/` subdirectory, and missing pack animations do not fall back to main pet assets).

If you previously installed the `dsh-pet` web plugin, you can either keep it (only `display` values `desktop` and `both` appear on the desktop) or uninstall it and download standalone assets inside `bot-glance` so you don't see a second pet inside the web UI.

## Playback & Wayland Window Model

- **Decoding**: GStreamer pipeline decoding VP9-alpha WebM videos (`vp9alphadecodebin`) into native GTK paintables.
- **Input shaping**: A transparent `gtk4-layer-shell` window spans the primary output while `wl_surface.set_input_region` restricts pointer hits strictly to the pet's bounding box and clickable speech bubble—everything around the pet passes clicks straight through to windows underneath.
- **Interactions**:
  - **Short click**: Toggles the Quick Prompt panel while playing click response animations and squash/stretch feedback (or wakes a sleeping pet first).
  - **Hold & drag**: Exceeding `widget.long_press_ms` (default 280 ms) switches into drag/throw/sling physics with screen-edge collisions and persisted coordinates under `[pet.positions.<id>]`.
  - **Right-click menu**: Open main window, Quick prompt, Reconnect, Actions, Sleep/Wake, Reset position, Reload config, About, and Quit.
- **Chat binding & DS-Bot**: Quick-prompt messages reuse one bound session: while it is running they are appended with `session/prompt`, and only after it has been finished for `pet.auto_new_session_secs` does the next message start a new session. `pet.default_cwd` sets the working directory of new sessions. The prompt panel and the pet menu expose a **New chat** action that clears the binding on demand; while DS-Bot is bound that action is hidden, because DS-Bot owns session creation and rollover. The settings page shows the binding switch only while the current DSH profile has the `ds-bot` bundle installed, and hides `default_cwd` / `auto_new_session_secs` once it is on. When `pet.ds_bot_enabled` names a bot, all messages go to that bot's `POST /v1/bots/{id}/messages` instead, and DS-Bot owns the context, compaction and session rollover. The bound bot is chosen from a dropdown fed by the DS-Bot API (`/api/bot-glance/ds-bot/bots` → DS-Bot `GET /v1/bots`), with a refresh action and inline API errors. The DS-Bot API server is off by default: enable it in DS Bot Settings → Connect → API and create an access token, then put it in `pet.ds_bot_token` (or `DS_BOT_API_TOKEN`). Binding changes apply live; if the endpoint or token is missing or invalid, quick prompts show an explicit error rather than silently opening a new native session.
- **Work status & speech bubbles**: Tracks DSH session activity across six states (*thinking / working / result / awaiting / success / error*) via `session/observeEvent` on DSH 0.3.0+ (falling back cleanly to four states on older DSH). Clicking a work-status bubble jumps straight to that session.

## Measured Resource Footprint

Measured on debug builds under software Vulkan rendering (`lavapipe`); hardware-accelerated compositors typically use less CPU:
- **Floating badge fallback**: ~20–40 MB RSS.
- **Single pet (playing idle loop)**: ~105.6 MB RSS, ~9–11.5% of one CPU core (~5–6% pure decoding; ~1% when paused).
- **Two pet instances**: ~174–228 MB RSS, ~19–21% of one CPU core.
- **Frozen / hidden**: < 1% of one CPU core when no frames are rendered.

## Current Capabilities & Out-of-Scope Features

**Included**: VP9-alpha playback, `config.jsonc` / user `main-config.jsonc` / pet pack support, multi-instance & `display` filtering, `pet.selected`, idle-steady playback with periodic interludes (default: one random action/turn/move interlude every 6 idle segments; interaction/event/work cues return to idle and reset that counter), click reactions, sleep mode, autonomous walking, drag/throw/sling/collision physics, context menu, per-pet position persistence, DSH work-status bubbles, local `say`/`whisper` bubbles, attribution dialog, and Guix packaging.

**Not included**: Name tooltips (`nameTooltipEnabled`), click sound effects (`clickSoundEnabled`), LLM-generated chatter, TTS/ASR, balance/weather/todo/note/meme UIs, mini-games, Electron/HTTP bridges, and multi-monitor spanning. (`eventsRefreshSec` is parsed for compatibility without scheduling periodic jobs.)

## License & Attribution

`bot-glance` source code is licensed under [MITNC-1.0](../../apps/agents/bot-glance/LICENSE).

Pet artwork and animations are sourced from [dsh-pet](https://github.com/PC2005-cloud/dsh-pet) v0.4.14 (code licensed under MIT; **assets treated as CC BY-NC-SA 4.0** — attribution, non-commercial, share-alike). `bot-glance` neither bundles nor distributes any `dsh-pet` assets; they are loaded exclusively at runtime from your local installation or user-initiated downloads. Attribution is also displayed in the pet's **About** dialog and DSH Settings.

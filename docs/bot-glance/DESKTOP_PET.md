# Native Desktop Pet

When `pet.enabled = true` and valid pet assets are available, the zero-GTK `bot-glance` daemon automatically upgrades its compact floating badge into a native Wayland + `libvpx` VP9-alpha desktop pet—no GTK4 in the resident process, no GStreamer, no Electron, and full interaction parity with the companion badge.

## Asset Sources & Discovery

`bot-glance` does **not** bundle or redistribute any pet artwork. At runtime, it locates assets in the following order:

1. **Explicit path (`pet.assets_dir`)**: If non-empty (must be absolute or start with `~`), reads only that directory. If invalid, falls back to the floating badge without searching further.
2. **Managed assets (`${XDG_DATA_HOME:-~/.local/share}/bot-glance/pet-assets`)**: Downloaded directly from npm (`dsh-pet@0.4.14` via jsDelivr) from the onboarding wizard or the native settings center (Appearance). Reads only the package's `config.jsonc` and `webm/` without applying legacy `dsh-pet` web-plugin `display` overrides.
3. **Existing `dsh-pet` installations**: Falls back to `$DSH_HOME/profiles/web/node_modules/dsh-pet/assets`, `desktop/...`, and sorted `$DSH_HOME/profiles/*/node_modules/dsh-pet/assets`.

### User Data Root & Pet Packs

- **User data root**: `DSH_PET_DATA_DIR` if set, otherwise `$DSH_HOME/dsh-pet`.
- **Main animation overrides**: `$DSH_HOME/dsh-pet/main-animation/webm/<name>.webm` takes priority over packaged `webm/`.
- **Pet packs**: `$DSH_HOME/dsh-pet/pet/<prefix>-config.json(c)` with flat per-pack animations under `$DSH_HOME/dsh-pet/pet/<prefix>-animation/<name>.webm` (no `webm/` subdirectory, and missing pack animations do not fall back to main pet assets).

If you previously installed the `dsh-pet` web plugin, you can either keep it (only `display` values `desktop` and `both` appear on the desktop) or uninstall it and download standalone assets inside `bot-glance` so you don't see a second pet inside the web UI.

### Making your own assets

Use the upstream [pet creation guide](https://github.com/PC2005-cloud/dsh-pet/blob/e80878acfd76699e8af06a20b78b19236d18ef6c/MAKE-YOUR-OWN-PET.md) and its [prompt recipes](https://github.com/PC2005-cloud/dsh-pet/tree/e80878acfd76699e8af06a20b78b19236d18ef6c/prompts). Work in a separate checkout with source footage you have permission to use. BOT Glance loads the finished pack; it does not install a video generator, run model requests or package the build tools.

1. Start with **1280×720, 24 fps** footage. For a clean green-screen MP4, put it in `step01/` and run `python3 scripts/chroma_step02.py`. For a hand-keyed MOV with alpha, put it in `pr/` and run `python3 scripts/pr_import_step02.py` instead.
2. Run `python3 scripts/normalize_step03.py` and `python3 scripts/encode_thumbs.py` in that checkout. The `step04/` files must be **640×360 VP9-alpha WebM at 24 fps**. The upstream HEVC-with-alpha route is for Apple playback, not this Linux player.
3. Compare decoded frame counts with the input and check transparency using `ffmpeg -c:v libvpx-vp9 -i step04/idle.webm -vf alphaextract -f null -`. Inspect the alpha plane, not just the codec tag: an opaque background also produces a valid VP9 file. Test loop seams, including sleep start → loop → wake.
4. Copy only finished clips into the corresponding `webm/` or flat pack directory above. In `config.jsonc`, list the idle clip under `animations.idle` without the extension. Point `pet.assets_dir` at the directory containing `config.jsonc`, not at a video. No DSH plugin installation is required.

Linux notes (upstream `e80878a`, checked 2026-12-28): `guix shell ffmpeg python python-numpy python-scipy` supplies the tools. The scripts use `ffmpeg.exe` and `ffprobe.exe` under `.tools/ffmpeg-9.0.1-essentials_build/bin/`; in the local checkout map those names to the native executables. If `overlay=…:shortest=1` drops the final frame of a 24 fps clip, use `settb=1/24,setpts=N` before the foreground `scale` filter in `normalize_step03.py` to match the background time base.

## Playback & Wayland Window Model

- **Decoding**: Pure-Rust EBML/WebM demuxer (`bot-glance-shared::pet::webm`) feeding a single-threaded direct `libvpx` VP9 color + alpha decoder (`crates/bot-glance/src/vpx_player.rs`) into double-buffered `wl_shm` Cairo surfaces (no GStreamer pipeline or thread pool).
- **Displays and input:** compact `zwlr_layer_shell_v1` surfaces sized tightly to the pet (`~462×260` default, never fullscreen) with an on-demand bubble/progress surface allocated only while visible (0 bytes SHM when hidden). Drag across a monitor seam to move to another display; per-monitor positions persist across restarts and relocate when a monitor disconnects. Only the pet and interactive bubble accept pointer events.
- **Agent progress:** when an agent reports structured steps, the work bubble shows the completed count and current item. Open the checklist to see all steps, then collapse it to return to the summary. This is a read-only view of the current session, not a personal task manager. Providers without steps keep the usual work bubble.
- **Speech tail:** every main speech, status and quota bubble has a soft centered 30×9 downward tail in the same surface color as the bubble. It shows and hides with the bubble, follows the pet as it moves, and uses theme tokens so it stays attached in light and dark themes. The expanded agent checklist does not get an extra tail.
- **Interactions**:
  - **Short click**: Toggles the Quick Prompt panel while playing click response animations and squash/stretch feedback (or wakes a sleeping pet first).
  - **Hold & drag**: Exceeding `widget.long_press_ms` (default 280 ms) switches into drag/throw/sling physics with screen-edge collisions and persisted coordinates under `[pet.positions.<id>]`.
  - **Right-click**: Use the pet menu for actions, Sleep/Wake and restoring that pet. After tray registration, Reload configuration, Reconnect and Quit move from the default pet menu to the tray. Explicit pack menus are preserved.
  - **If a pet disappears**: Right-click the BOT Glance tray icon and choose **Reset companion position**. Startup, display changes and completed moves check the visible part of the actual input region, not the transparent canvas or speech bubble. An unreachable pet returns home; if the pack anchor is also unreachable, the hit box is centered.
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

- **Pack reactions:** `clickSoundEnabled` controls the optional `sound/click-duck.wav` (0.5 volume, shared 100 ms throttle). Chinese phrases use the pack’s `workStatusTexts` first, falling back to localized text. The Images menu previews `memes/<name>.png` from the description table. Extra packs use `pet/<prefix>-memes/`. Waiting, success and error transitions choose a picture once, not on every stream update. No image is required.
- **Quota:** turn on Show balance under Appearance. In Quota & alerts choose local Magpie (default `http://127.0.0.1:3425`) or [AI UsageBar](https://github.com/akitaonrails/ai-usagebar). For the latter, make sure `ai-usagebar usage --json` works on the application’s PATH; the app does not install the CLI or manage its accounts. Use Discover plans to pick a plan or a single window. The pet menu checks that target, or the lowest remaining window by default. Missing data does not count as 0%.
- **Alerts:** follow the display target, watch everything, or select multiple entries. Each threshold fires on a downward crossing, not on startup or every poll. An empty watched window limits its plan. All plans limited, one plan limited and a refill to 100% are separate switches. `eventsRefreshSec.balance` controls polling (default 1800 seconds). A manual check reports the selected target, not an unrelated alert.
- **Custom lines:** choose a local [JSON line pack](PET_LINES.md). Each supplied scene replaces the default pool, an empty list silences it, and omitted scenes retain their usual behaviour. Repeated work events share a six-second display interval. Actual text changes slide smoothly; waiting, completion and errors take priority.
- **Plugin control:** update both bundled plugins alongside the application. Their [unified local driver](DRIVER.md) accepts commands, reports state and lets a user interaction interrupt external control. `notify` is an in-app toast, not an OS notification.

**Not included**: LLM-generated chatter, separate chat or memory, TTS/ASR, weather, notes, mini-games, Electron or a public HTTP API.

## License & Attribution

`bot-glance` source code is licensed under [MITNC-1.0](../../apps/agents/bot-glance/LICENSE).

Pet artwork and animations are sourced from [dsh-pet](https://github.com/PC2005-cloud/dsh-pet) v0.4.14 (code licensed under MIT; **assets treated as CC BY-NC-SA 4.0** — attribution, non-commercial, share-alike). `bot-glance` neither bundles nor distributes any `dsh-pet` assets; they are loaded exclusively at runtime from your local installation or user-initiated downloads. Attribution is also displayed in the pet's **About** dialog and DSH Settings.

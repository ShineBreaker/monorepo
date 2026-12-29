# Native Desktop Pet

When `pet.enabled = true` and valid pet assets are available, the zero-GTK `bot-glance` daemon automatically upgrades its compact floating badge into a native Wayland + `libvpx` VP9-alpha desktop pet—no GTK4 in the resident process, no GStreamer, no Electron, and full interaction parity with the companion badge.

## Multi-Format Pet System

BOT Glance supports three pet backends behind one catalog and one rendering surface. Exactly one pet is ever shown on the desktop; the app never renders multiple pets simultaneously. The selected id is stored in `pet.selected`; an empty value means "auto-pick the first available entry" rather than "show all".

### Pet formats and id namespaces

| Format | Id form | Contents | Renderer |
| --- | --- | --- | --- |
| Legacy dsh-pet video | `<pet-id>` (bare) | `config.jsonc` + VP9-alpha `webm/` clips | `libvpx` video player |
| Codex / Petdex sprite | `codex:<slug>` | `pet.json` or `metadata.json` + `spritesheet.webp`/`.png` | Sprite-sheet frame player |
| Galgame-style portrait | `portrait:<id>` | `portrait.json` + per-state still images | Static image with optional cross-fade |

Bare ids keep full backward compatibility with existing dsh-pet packs, saved positions under `[pet.positions.<id>]`, and the old `pet.assets_dir` discovery. New formats are namespaced so a Codex slug and a local portrait id can never collide with a legacy pack id.

If the configured id is missing or invalid at startup, the catalog falls back, in deterministic order, to the first available entry. A pet that fails to decode is skipped during discovery rather than taking down the daemon.

### Discovery roots and environment variables

All path resolution goes through `bot_glance_shared::pet::paths`, which treats an environment variable as valid only when it is a non-empty absolute path. Relative or empty overrides are ignored and the next root is tried.

- Managed data root: `BOT_GLANCE_DATA_DIR`, else `$XDG_DATA_HOME/bot-glance`, else `~/.local/share/bot-glance`.
  - Legacy downloaded assets: `<data>/pet-assets`.
  - Managed Codex packs: `<data>/pets/codex/<slug>/`.
  - Managed portrait packs: `<data>/pets/portraits/<id>/`.
- External Codex roots are **read-only discovery sources**: `PETDEX_PETS_DIR`, else `$PETDEX_HOME/pets`, else `$CODEX_HOME/pets`, else `~/.codex/pets`, else `~/.petdex/pets`.
- DSH roots: `DSH_HOME` (else `~/.dsh`), with `DSH_PET_DATA_DIR` overriding the legacy user pack root.
- Petdex API: `PETDEX_URL` (default `https://petdex.dev`); asset/thumbnail host: `PETDEX_ASSETS_URL` (default `https://assets.petdex.dev`). Non-loopback `http://` URLs are rejected; only `https` and local loopback `http` are accepted.
- Thumbnail cache: `$XDG_CACHE_HOME/bot-glance/petdex-thumbs`.

The daemon only writes into its own managed roots. External Codex/Petdex directories are scanned but never modified, synced, or deleted.

### Codex / Petdex sprites

- Slugs must match `^[a-z0-9][a-z0-9-]{0,62}$` and cannot start with `-`.
- The atlas parser supports the documented v1/v2/v3 layouts and the standard 8×9 / 8×10 / 8×11 frame grids with a `192:208` frame aspect. Explicit frame/grid metadata takes priority; an invalid explicit layout is an error, never a silent mis-slice.
- The sprite sheet defines nine animation rows: idle, running-right, running-left, waving, jumping, failed, waiting, running, review. The shared layer resolves work-state names onto these rows (thinking/result fall back to `review`, then `running`/`idle`; working to running; waiting to waiting; error to failed; success to a one-shot jump). This mapping is a BOT Glance policy, not an upstream Petdex requirement. See "Renderer integration status" below for what the resident process currently drives.
- `[pet.codex]` configures `size` (64–480 logical px), `pixel_crisp` (nearest-neighbour scaling), `patrol` (autonomous walking), and `physics_throw`.

### Petdex community search and install

The settings gallery searches `GET /api/pets/search` with `q`, `sort` (`popular|installed|recent|alpha`), `cursor`, `limit=24`, and `includeMeta=0`. Thumbnails load from `/pets/<slug>/thumb.webp` and are cached on disk. Install calls `GET /api/install-pet/<slug>`, validates that every returned asset URL is on the trusted `assets.petdex.dev` origin (no cross-origin redirects, no credentials, no query/fragment), downloads with a byte cap, verifies the sheet decodes and has a valid grid, then atomically renames a staging directory into the managed root. Installing an existing slug replaces it after staging succeeds; failures leave any previous pack intact. Network I/O runs on a dedicated Tokio worker thread, with results returned to the GTK main loop, so requests never block the UI process.

### Portrait editor

Portrait packs are simple state-to-image maps, designed for galgame-style static立绘 rather than frame animation. The editor is a separate focused GTK4 window (not a fifth settings page) and provides:

- Eleven state slots: `idle`, `thinking`, `working`, `waiting`, `success`, `error`, `result`, `click`, `drag`, `sleep`, `whisper`. Only `idle` is required; missing states fall back to `idle`, and `working` may fall back to `thinking`.
- A live preview stage, per-slot thumbnails, file pickers, and drag-and-drop of PNG/WebP/JPEG images.
- Folder auto-matching by localized and English filename keywords (待机/idle, 思考/thinking, 工作/working, etc.). Matching only fills the draft; nothing is written until the user saves.
- Per-pack `size`, `fade_ms` cross-fade, `fixed` position, `physics_throw`, and optional idle `breathing`.
- Atomic save into `<data>/pets/portraits/<id>/`: images are copied into `images/`, the manifest is written and re-validated, and only then is the staging directory renamed into place. Saving a new pack generates a stable unique id (including for non-ASCII names); saving an existing `portrait:<id>` updates that pack. The editor tracks unsaved changes and confirms before discarding. After save it selects the new pet and hot-reloads the daemon.

### Renderer integration status

The shared catalog, parsers, path/root resolution, atomic install/save, the GTK pet library, the Petdex gallery, and the portrait editor are implemented and covered by unit tests. The resident Wayland process currently instantiates the selected Codex/Portrait backend and composites its first frame through the shared geometry and Cairo path. The remaining runtime wiring — advancing sprite/portrait frames from the event loop, routing work/click/drag/throw events into `set_visual_state`, and the deadline-based idle wakeup that replaces the fixed 16 ms tick — is designed and partially staged but not yet fully connected on `main`; the daemon still uses the existing fast-tick loop. Until that lands, newly installed Codex/Portrait pets are selectable and render their idle/first frame, but do not yet animate or react to work status in the resident process. Legacy dsh-pet video playback is unchanged and fully supported.

### Safety and data-handling rules

- Image decoding is pure-Rust (`png`, `webp`, `jpeg`) with no extra system C libraries, bounded by file size, dimensions, and total pixel count. Alpha below a small threshold is cleared, matching the legacy VP9-alpha pipeline.
- Managed pack ids and on-disk directory names are validated; paths must stay inside their root, symlink escapes and `..` segments are rejected, and external roots are never deletion targets.
- Deleting a pet is allowed only for managed, id-namespaced directories and requires an explicit confirmation dialog. External packs are discovered but never deleted.
- All writes go through staging + atomic rename (and `renameat2` exchange where available), so a failed import, download, or save never leaves a half-written active pack.
- The resident daemon stays GTK-free; all settings, gallery, and editor UI lives in the on-demand `bot-glance-ui` process.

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

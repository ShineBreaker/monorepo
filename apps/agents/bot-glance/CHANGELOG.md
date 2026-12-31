# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Versioning and release rules are documented in [docs/RELEASE.md](../../../docs/bot-glance/RELEASE.md).

## [Unreleased]

## [1.0.3] - 2027-01-01

### Added

- DS-Bot API endpoint and masked API token inputs in the DSH advanced settings, so the token can be entered without editing `config.toml`; DS-Bot binding now picks the bound bot from the live bot list (graphical picker with a "native sessions" option and refresh) instead of a raw Bot ID text input.

### Changed

- Settings Center: Interface language moved to Appearance; the DSH frontend cards and startup toggle moved into the DSH card on the Connection page; the former General page is now an About page with a brand hero and recommended projects (featured `dsh-glance`, DeepSeek Harness, `dsh-pet`).

### Fixed

- Quick Prompt, Big Bang, toasts and pet context menus now follow the companion layer (`pet.layer` in pet mode, `widget.layer` in badge mode) instead of always using the overlay layer.
- Keep the desktop pet after a throw lands: the landing position save triggered a config reload, and relaying the unchanged layer onto the hidden bubble committed a layer surface whose cached anchors/size had been reset by unmap, so niri/smithay closed the Wayland connection and left the daemon headless. Layer changes are now skipped when unchanged and deferred to `prepare_present` while the surface is unmapped.
- Keep re-shown bubbles above windows: niri/smithay resets a layer surface's pending layer to Background on unmap, so the remap after the first hide landed the bubble in the Background layer behind normal windows (the pet stayed on Top). `prepare_present` now re-sends the full layer state including the configured layer before every remap.

## [1.0.2] - 2026-12-31

### Changed

- Bot-side linking now owns the DS Bot appearance bridge: `bot-glance-dsh-plugin` consumes the appearance snapshot published by `dsh-glance-plugin` (`window.__dshGlanceAppearance` / `dsh-glance:appearance`) and takes over DS Bot themes, settings-panel layout and sidebar styling via `lib/client.dsbot.js`. `dsh-glance` no longer knows about DS Bot.

### Fixed

- Keep the desktop pet after a hidden layer-surface bubble is shown again with the same size: `LayerSurface::prepare_present` now re-sends the full layer state (anchors, exclusive zone, keyboard interactivity, size, margin) after an unmap instead of only the anchors. On niri/smithay a remap without `set_size` produced `width 0 requested without setting left and right anchors`, killing the Wayland connection and leaving the daemon headless with no pet.

## [1.0.0] - 2026-12-30

### Added

- Default to DeepSeek Harness Desktop for DSH windows. Select `dsh-glance` in General for direct session navigation; existing explicit choices are preserved.
- Add a **Plugin install profile** field under DSH → Advanced, defaulting to `desktop` for DeepSeek Harness Desktop. Plugin detection, installation, resync and removal follow this profile; `desktop` uses the official desktop CLI, while other profiles use `dsh`.
- Recover active pets or the badge from the system tray without opening the DSH frontend. Automatically return an unreachable pet to a safe position after startup, a move or a display change. Re-register when the tray service restarts.

### Fixed

- Use the same full-width menu rows for Actions, nested groups and commands. Navigate one level at a time with a pinned back row and keyboard controls.
- Keep Quick Prompt, Big Bang, menus, the meme picker, About and notifications anchored to the companion as it moves. Use the actual popup size to avoid screen edges, and leave enough transparent space for soft shadows.
- Recover after a UI launch fails, report CLI errors, and avoid reentrant GTK close panics. The UI exits after five idle seconds, not during an active download or a pending prompt.
- Preserve invalid configuration, reject malformed quota thresholds, honor locale overrides on reload and keep backend switches consistent with effective settings.
- Restore Quick Prompt draft/attachment recovery, duplicate submission protection, clipboard paste, ordered sticky notifications, and Big Bang clipboard fallback and full-text selection.
- Restore SVG badge icons through a short-lived decoder, output-aware placement and hot-unplug recovery, sling gestures, badge menu actions, and DSH error priority. Keep checklists session-specific, page through all reported steps, and respect silent work lines and quota preferences.
- Use the correct IPv6 loopback address and a shared request deadline for Magpie. Derive Debian runtime dependencies from both ELF files and verify packaged plugins, image loaders and helpers.

### Changed

- Redesign the Settings Center into five flat pages (Connections, Appearance, Interaction & lines, Quotas, General) with embedded Petdex Community and Portrait Editor subviews, visual companion mode cards, a grouped thumbnail pet gallery, live badge preview stage, clickable speech-bubble lines preview, custom Cairo quota meter with interactive threshold chips, blur-save inputs, and DSH session defaults scoped to the DSH backend card.
- Exchange two reusable ARGB buffers instead of copying each frame. Limit concurrent sound helpers. Add an isolated Wayland measurement recipe and distinguish the resident executable from the full GTK installation.

## [0.8.0] - 2026-12-29

### Changed

- **Dual-process architecture (`bot-glance` daemon + on-demand `bot-glance-ui`):**
  - Split the desktop application into a zero-GTK resident Wayland daemon (`crates/bot-glance`), a shared GUI-free domain crate (`crates/bot-glance-shared`), and an on-demand GTK4 UI binary (`crates/bot-glance-ui`).
  - Replaced `gtk4` + `gtk4-layer-shell` + `gstreamer` in the resident daemon with native `wayland-client` (`zwlr_layer_shell_v1` + `wl_shm` + Cairo/Pango) compact surfaces (pet surface sized to the pet instead of fullscreen; bubble surface allocated only while visible) and a pure-Rust EBML/WebM demuxer + single-threaded direct `libvpx` VP9-alpha decoder (`vpx_player.rs`).
  - Moved the Settings Center, Quick Prompt, Big Bang, Toasts, context menus, meme picker, about card, and asset downloader into `bot-glance-ui`, launched on demand with `GDK_DISABLE=gl,vulkan`, `GSK_RENDERER=cairo`, and `MALLOC_ARENA_MAX=2`, and automatically exiting 5 seconds after its last window closes so idle UI memory returns to the OS.
  - Replaced `jieba-rs` + `include-flate` + `zstd` (previously permanently leaking ~30 MiB Private_Dirty after a single Big Bang call) with a zero-heap static BiMM Chinese/English/URL tokenizer in `bot-glance-ui`.
  - Replaced `reqwest` in `pet/balance.rs` with pure `std::net::TcpStream` loopback HTTP; added `opt-level = "s"`, `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, and `strip = true` to `[profile.release]`.
  - Redesigned the Settings Center per `docs/DESIGN.md` into 4 flat pages (**Connections**, **Companion**, **Quotas**, **General**): removed single-item sidebar groups and decorative icon-tile soup, enforced 2 font weights (`400`/`700`), `>=12px` typography, WCAG 2.2 AA Light/Dark contrast tokens, fixed GTK 4.22 dark-mode detection across `gtk-interface-color-scheme` / `gtk-application-prefer-dark-theme` / `GTK_THEME`, added native `FileDialog` pickers, valid JSON lines-template export, preloaded live quota readings, instant live language switching, and true `destroy()` on close.
  - Stripped obsolete WebKitGTK 6.0, GStreamer, `bubblewrap`, `xdg-dbus-proxy`, `oniguruma`, and `zstd` dependencies from `manifest.scm`, Guix package definition, `.deb`/`.rpm`/AppImage scripts, and release workflows, replacing GStreamer with `libvpx`.
- **Borderless solid-surface UI:** removed every wireframe `1px/2px solid` border across cards, buttons, entries, spin buttons, dropdowns, segmented controls, chips, sliders, switches, progress bars and popups; hierarchy now relies on tonal surface levels and light elevation shadows, with unified 36px control height and shared light/dark tokens. Added tests that forbid wireframe borders and verify WCAG 2.2 AA contrast for all text/accent surfaces in both themes.
- **Settings copy cleanup:** removed explanatory page subtitles, card descriptions and per-row notes across all four settings pages, tightened the Chinese/English labels, simplified the shared `page_header`/`section_card`/`setting_row` helpers, and corrected the auto-new-session label to match its minute/hour presets.
- **Wayland pet bubbles:** replaced the 1px-stroked bubble with a seamless single-path frosted card and layered soft shadow whose tail flips to the top when placed below the pet. Meme bubbles follow `dsh-pet`'s `7.4725 × --f` dimensions (≈157px at a 462px pet), crop the image full-bleed into the rounded bubble without any caption text, sample the image edge color for the tail (including dark full-bleed memes), and flip below the pet when there is not enough room above.

### Fixed

- Fixed layer-shell surfaces getting stuck after hide/remap by resetting configure state and properly completing the configure/ack sequence; stopped static badges from redrawing at 60Hz and switched bubble/PNG painting to `Operator::Source` with `Filter::Bilinear` for crisp, seam-free edges.
- Guarded `gtk4_layer_shell::is_supported()` behind a Wayland backend check so the Settings Center also opens cleanly on X11, and made Enter submit the lines-pack path entry.
- Work-status bubbles no longer show both a meme and a duplicate caption (cropped meme bubbles stay image-only), and silent work lines no longer pick a meme. 

## [0.5.0] - 2026-12-29

### Added

- Redesigned the native settings center into six focused pages in a grouped sidebar (Backends & Plugins, Appearance, Quota & alerts, Lines, Assistant & Interaction, General & about) with 960×720 layout, icon-backed settings rows, a large pet preview with thumbnail grid, a visual quota overview with threshold marks and semantic warning/error colors, and a lines-pack reference page.
- Every main pet bubble (speech, work status, quota) now has a soft centered bottom tail in the same theme-aware surface color, following the pet together with the bubble; the expanded checklist stays tail-less.
- Point the setting at a local lines JSON (`version: 1`) to replace the generated work and quota lines per scene: missing scenes keep the built-in behaviour, an empty array silences that scene (no bubble text and no meme), provided scenes use only your sentences, invalid files report a located Chinese/English message, and the bundled guide [`docs/bot-glance/PET_LINES.md`](../../../docs/bot-glance/PET_LINES.md) walks through writing one.
- Prefer the active pet pack’s work phrases in Chinese, show local meme thumbnails on demand and pick a picture when waiting, finishing or reporting an error. Alma and DSH share compact tool descriptions.
- Read-only agent checklists show completed steps and the current item. Expand or collapse the list in the work bubble; no personal task storage or reminders are installed.
- Choose a Magpie or AI UsageBar plan or window in Quota & alerts (the balance switch lives there, with its Magpie URL). Configure independent alert targets, threshold crossings, exhaustion and refill notices. The first reading stays silent.
- Animate real speech changes and coalesce competing tool and session updates so work bubbles no longer cycle on each event.
- **Breaking:** both bundled plugins use the application-owned `bot-glance.sock` v1 protocol. Update both plugins with the application. The old Alma-only socket is no longer served.
- Clicking a pet now plays the bundled `sound/click-duck.wav` from the dsh-pet asset pack (0.5 volume, 100ms throttle shared across instances); the existing `clickSoundEnabled` pet switch controls it.
- Split the backend Port and adapter config schema into `bot-glance-backend-api`, move DSH and Alma integrations into independent adapter crates, and provide a shared black-box conformance testkit.
- Add adapter-owned config field validation and generic window-target routing for backend launchers.
- The DSH backend now owns the bundled `bot-glance-dsh-plugin`: it detects the plugin from the DSH web profile's `dsh.profile.bundles` and installed version, installs or updates it with `dsh plugin --profile web add file:<dir>`, and uninstalls it with `dsh plugin --profile web remove <package>`. The plugin action button reads **Install plugin** / **Update plugin** / **Resync plugin** depending on the detected state.
- Multi-monitor support on GTK Wayland: the pet can be dragged across monitors (the part that leaves the bound monitor is mirrored on the adjacent one), thrown and left to roam over the whole monitor union, restores its per-monitor position on startup, relocates itself when a monitor is unplugged or moved, and the badge, prompt panel and toast now follow the monitor they belong to.

### Changed

- Extend module-boundary and release-version checks to cover adapter crates and all Cargo Workspace package versions.
- Keep run identifiers separate from optional conversation targets; DSH pet state remains driven by the bridge path to avoid duplicate stream updates.
- Route per-backend event subscriptions through the manager Port instead of retaining an Alma adapter handle in the desktop runtime.
- Backend marks now use each project's own official icon (Alma app icon and DSH whale), embedded as assets; the Alma icon is re-cropped to fill the canvas so both marks render at the same size.
- Tray icons now render a background-free mark from `assets/bot-glance-tray.svg` (the speech-bubble companion with a thin brand outline) instead of the full squircle app icon.
- The bundled DSH plugin is renamed to `bot-glance-dsh-plugin` (package name, Cordis patch id/name, client module id/name and its own CSS variables/data attributes) and its version is aligned with the bot-glance release; `scripts/release.mjs` now checks and bumps it alongside the Alma plugin manifest.

### Fixed

- Work-status bubbles no longer reshuffle their phrase on every streamed delta, work-state transition, or tool result: deltas only re-arm the work state when the session changes, state changes within the 6-second rotation interval update the animation slot while keeping the current phrase, and same-slot updates without a task keep the previous bubble text.
- Alma thread events now carry the readable thread title (resolved from `GET /api/threads/:id` and cached briefly) instead of showing the raw thread id as the toast / tooltip title.
- Dropping a file from a drag source that only offers a URL-encoded absolute path as `text/plain` now resolves to the local file path instead of opening the Big Bang popup with the encoded path.

## [0.2.0] - 2026-12-28

### Changed

- **Breaking:** split the DSH WebKit6 frontend, its appearance plugins and `[main_window]`/`[theme]` configuration out into the standalone `dsh-glance` package. Bot-glance no longer depends on WebKit6; `--open-main`, `--open-session`, Quick Prompt and toast opens now generate `dsh://open` / `dsh://session/<id>` deep links and launch the configured `[dsh].frontend` (currently only `dsh-glance`).
- Unified the user-visible brand to **BOT Glance** across the desktop entry (`Name=BOT Glance`, bilingual comments, `Exec` launches the resident companion instead of forcing `--open-main`), i18n window titles/brand row/tray tooltip/tray quit label, plugin metadata, package descriptions, READMEs and docs. Technical identifiers (`bot-glance` binary/package, config paths, DBus ids) stay unchanged.
- Graphical settings pass and design-system convergence: the companion form is now three illustrated selectable cards (desktop pet / minimal badge / hidden) with accent ring and check badge; installed pets render local preview thumbnails in selector cards; Alma and DSH cards gained vector backend marks and busy/connecting status pills; badge size shows a live circular preview dot and opacity shows a transparency swatch, slider and percentage readout. Spacing moved to the 4/8px grid with unified card/row paddings, switch tracks are 44×24 with 20px knobs and stronger off-state contrast, entries and spin buttons share borderless solid surfaces, buttons share height/radius, segmented controls have a dedicated track token, and preview thumbnails clip to rounded corners.

### Added

- New BOT Glance application icon: a friendly flat teal squircle with a speech-bubble bot face, glancing eyes and a warm amber antenna; rendered to the 512px PNG and 32/64px SNI tray bitmaps.
- Backends & Plugins settings page now has a header **Refresh** button that re-probes all backends and reloads every enabled backend's bot list (`ListAllBots`), plus a per-backend **Reconnect** button that restarts Alma's realtime subscription / the DSH bridge and refreshes that backend's detection and bot list (`RefreshBackend`).
- General settings now offers a **DSH frontend** selector (`[dsh].frontend`, currently `dsh-glance`) and an **Open DSH frontend on startup** switch (`[dsh].open_on_startup`).

### Fixed

- Settings center choice cards, empty-state tiles, backend marks and check badges now center their Cairo vector icons correctly (`GtkCenterBox` instead of a left-packing horizontal `GtkBox`).
- Quick Prompt's open button follows the selected target: Alma targets open the Alma window / DM thread via `alma://thread/<id>`, while DSH targets launch the configured frontend with `dsh://open`. Alma toast clicks now raise Alma on the corresponding thread; Alma launching uses the GDK app launch context `xdg-activation` token and falls back to the standard `zwlr_foreign_toplevel_manager_v1` protocol so the existing Alma window is focused without compositor-specific IPC. Alma plugin hook events carrying `threadId` are resolved back to the real Bot name, thread id and last-active target.

## [0.1.2] - 2026-12-27

### Fixed

- The DSH main window's torn-down WebView is now actually released: the
  paste-bridge handler connected to its own `UserContentManager` captured the
  `WebView` strongly, a reference cycle that kept the old page and its
  `WebKitWebProcess` alive after every remount (settings-plugin refresh, page
  retry or idle teardown).
- The Alma plugin manifest test now follows the workspace version instead of
  a hard-coded `0.1.0`, so version bumps no longer fail the release gate.

## [0.1.0] - 2026-12-27

### Added

- Native GTK4 settings center (`--open-settings`, four pages: Backends & Plugins, Pet & Appearance, Assistant & Interaction, General), independent of WebKit. Backend hot switches run probe → bundled plugin install/update → connect validation, with default Bot selection, loopback-only Alma URL validation, DSH home and manual launch-url overrides, plugin resync and explicit uninstall. Pet assets download natively from Rust (`dsh-pet` v0.4.14 via npm/jsDelivr) into `${XDG_DATA_HOME:-~/.local/share}/bot-glance/pet-assets`.
- Multi-backend runtime (`BackendManager`, `DshBackend` bridge-event adapter, `AlmaBackend` HTTP control + WS `/ws/threads` + Unix Socket pet bridge with 0600 permissions) and `[backends]` / `[backends.dsh]` / `[backends.alma]` configuration with `Config::save_full` preserving unknown sections and positions.
- Zero-dependency `plugins/bot-glance-alma-plugin` exposing `pet_notify` / `pet_express` and mapping them to core `PetAction::{Say, Emote, Remind}`; `AlmaBackend::enable_backend()` installs, enables and refreshes it through the local Alma API.
- Quick Prompt multi-Bot target chip: in-panel floating Bot-switcher dropdown (Wayland layer-shell safe, no focus-loss dismissal), live background Bot refresh, fixed bottom backend-management shortcut, follow the most recently active Bot or pin a `backend · bot`; a fixed target falls back to Auto when its backend is disabled, and the no-backend state points to the backend settings page.
- Tray/context menu settings entry and conditionally visible *Open main window* (only when compiled with `dsh-webview` and `backends.dsh.enabled = true`); `--open-main` / `--open-session` open the settings backend page when the DSH main window is unavailable.
- Live companion mode hot-switching (`[pet].mode = "pet" | "badge" | "hidden"`) in the Pet & Appearance settings page with real `done/total` asset download progress.
- Unified humanized rotating pet work-status phrases (24 bilingual lines blended with character-pack `workStatusTexts`, rotating every 6 s without back-to-back repeats) and a hard 3-line ellipsized bubble cap, eliminating raw internal event labels (`message added`, `generating`) and raw streaming/path dumps from pet bubbles and toasts.

### Changed

- Renamed `dsh-glance` to `bot-glance` with a clean switch (D24): configuration,
  data and state now live under `~/.config/bot-glance`, `~/.local/share/bot-glance`
  and `~/.local/state/bot-glance`; environment variables use the `BOT_GLANCE_*`
  prefix and the application id is `org.botglance.App`. No legacy
  `~/.config/dsh-glance` or `DSH_GLANCE_*` fallback is kept.
- Split the repository into a Cargo Workspace: `crates/bot-glance-core` is the
  GUI-free core library (config, auth, DSH/DS-Bot client, i18n, onboarding,
  pet status/assets and multi-backend contracts) and `crates/bot-glance` is the
  GTK4 desktop binary; bundled DSH plugins moved to
  `plugins/bot-glance-dsh-plugin` and `plugins/bot-glance-dsbot-plugin`.
- Added core multi-backend domain contracts (`BackendId`, `BackendCapabilities`,
  `BackendDetection`, `PluginState`, `BotProfile`, `BotRunState`, `BotEvent`,
  `PendingAction`, `PetAction`, `BackendAdapter`, `BotClient`, `PluginInstaller`).
- Isolated the optional DSH WebKit6 main window behind the `dsh-webview` Cargo
  feature; the binary builds with `--no-default-features --features blur-fallback`
  without WebKit6.
- `plugins/bot-glance-dsh-plugin` is now a 7-field appearance plugin (`main_window.opacity/blur/blur_radius/inject_transparent_css`, `theme.palette/variant/custom_colors`) with `launch-url` sync; pet, language, asset download and backend settings moved to the native settings center. The General page offers the 3 language options (`zh-CN`, `en`, `auto`, applied on restart), while `UiConfig::default()` keeps `ui.language = "zh-CN"`.
- Startup opens the DSH main window only when `main_window.open_on_startup = true`; the 5-step wizard remains only in the available DSH main window when onboarding is incomplete. With no backend enabled, no connection is created while the companion/tray stay usable.
- Alma toast clicks call `AlmaBackend::activate_thread` (`POST /api/threads/:id/activate`) and show a localized hint to switch to Alma instead of faking desktop focus. Alma exposes no approvals/questions (`respond_action` returns `Unavailable`) and cancels runs via WS `stop_generation`.

### Removed

- Removed the built-in TUI (`--tui`), including `src/tui/`, the `tui` i18n
  catalog, and the `ratatui`, `crossterm`, `tui-input` and `tui-markdown`
  dependencies.

## [1.3.3] - 2026-12-27

### Added

- Debug mode now carries enough context to diagnose a WebKit crash: log lines
  get local timestamps and module targets, the page console, uncaught JS errors
  and unhandled rejections are forwarded to the log, the injected menu script
  emits adopt/place traces, the last 1000 log lines stay in a ring buffer, and
  a web-process termination writes a crash report (reason, URI, window state,
  environment whitelist and recent logs) under
  `~/.local/state/bot-glance/crash-*.log`. `just run --debug` stops the
  running instance and starts the debug build with `BOT_GLANCE_DEBUG=1 --open-main`.

### Changed

- Normal runs log only warnings and above (`just run` no longer sets
  `RUST_LOG=info`).

### Fixed

- Stop the WebKit process from crashing when options are hovered in the DSH 0.4
  model selector. WebKitGTK 2.50.3's AT-SPI accessibility bridge emits an
  `ActiveDescendantChanged` D-Bus signal when `aria-activedescendant` changes
  and dereferences a null accessible object (SIGSEGV in the web process); the
  model selector's searchbox updates that attribute whenever hover or keyboard
  navigation changes the highlighted model. The injected menu script now
  blocks writes to `aria-activedescendant` before React mounts; highlighting and
  keyboard navigation still use React state.
- Fix the DSH 0.4 model selector menu (`[data-model-menu]`) positioning as
  well: it positions itself with `position-area` and `@position-try` instead of
  `data-anchor-side`, so the WebKitGTK anchor workaround left it to the kernel's
  broken fallback chain (computed insets in the thousands of pixels; the
  fallback pane landed off-screen). The injected script now adopts any
  `[data-menu-material]` popup positioned by `position-area`, disables
  `position-area`/`position-try-fallbacks`/self-alignment, places it with
  explicit `anchor()` insets while preserving its horizontal alignment edge,
  and resolves anchor names declared in stylesheets instead of inline styles.

## [1.3.2] - 2026-12-26

### Fixed

- Tint only the DSH application shell frame instead of every `_frame` element:
  DSH 0.4 also gives its conversation chat view a `_frame` suffix, so the
  previous broad selector painted an extra 86% opaque layer over the chat
  and the conversation pane still looked solid.
- Stop treating DS Bot 0.4.16's settings-intent search dialog as a full-screen
  settings host. Opening settings now keeps the current window content visible
  behind the search box, and the "All settings" sheet expands edge to edge
  again (its LiquidSurface wrapper is resized and its centring offsets cleared).
- Give the DS Bot left column the same frosted-glass treatment as the DSH
  native main window while keeping sidebar/main contrast: the main canvas uses
  the theme `bg-base` at the configured translucency, and the sidebar stacks
  its own `sidebar-fill` layer at a net opacity 8% (light) / 14% (dark) above
  the canvas, with the same formula applied to the DS Bot adapter plugin's
  `.bt-leftcol` tint.
- Align the DSH native main window with the DS Bot page surface hierarchy:
  the application frame returns to the main-canvas `bg-base` tint while the
  sidebar carries the separate `sidebar-fill` layer; full-screen settings
  panels and the DS Bot settings sheet now use the main-canvas color that
  matches the rest of the window.

### Changed

- Move DS Bot-specific settings/search adaptation out of the core CSS and
  `bot-glance-dsh-plugin` into a second bundled DSH plugin,
  `bot-glance-dsbot-plugin`, shipped alongside `bot-glance-dsh-plugin` in the
  Guix package and AppImage/deb/rpm staging. Core styles and
  `bot-glance-dsh-plugin` now only handle the official DSH settings panel.
- Update the first-run wizard: the plugin step now lists both bundled
  bot-glance plugins and recommends installing DS Bot (currently the
  DSH 0.4-compatible `0.4.16-alpha.11` build), and the welcome page mentions
  both plugins and DS Bot.

## [1.3.1] - 2026-12-26

### Fixed

- Clear the conversation root's opaque background on DSH 0.4.0-alpha.1: DSH now
  wraps the conversation root in a `display: contents` `data-slot="main.conversation"`
  wrapper between `_mainPanel` and the conversation `_root`, so the old direct-child
  selectors stopped matching and the chat pane stayed solid instead of showing the
  main window's frosted glass; add a slot-marked selector while keeping the DSH 0.3
  selectors.

## [1.3.0] - 2026-12-25

### Added

- Big Bang quick-prompt popup (`bot-glance --big-bang` or middle-click):
  splits clipboard text into clickable word/sentence chips (Chinese
  segmentation backed by `jieba-rs`), supports click dispatch and
  press-drag sweep across ranges, and uses the unified borderless
  icon-first popup stylesheet.
- Unified popup styling: a DESIGN.md-derived popup stylesheet in
  `src/style.rs` shared by tray menus, prompt panel, Big Bang and toast
  popups, with consistent radii, spacing, light/dark contrast and
  borderless icon-first rows.
- TUI command palette (`Ctrl+P`) and `Ctrl+X` leader chords, interactive `/`
  slash-command and `@` file-mention popups, global session search, session
  rename/fork/archive/pin, reasoning-effort and theme switching, multi-select
  questions, copy/export actions, and a docked 42-column Workspace sidebar
  above 120 columns (drawer below). Bot mode shows a default 24-column
  sidebar at ≥48 columns (drawer below) with clickable expand/collapse
  buttons (`Ctrl+B`, `Ctrl+X b`, `/sidebar`).
- TUI input/editing additions: `Ctrl+W` word operations, undo/redo
  (`Ctrl+Z`/`Ctrl+Y`/`Ctrl+Shift+Z`), prompt history at scroll edges and
  `Ctrl+X e` to edit the prompt in `$EDITOR`.
- Main window and shell performance: adopt Cordis shell optimizations in the
  built-in DSH plugin client and native WebView bridge, covered by plugin
  regression tests.
- TUI clipboard paste: `Ctrl+V` and middle-click read the system clipboard
  (`wl-paste` with Wayland priority, `xclip` fallback) with a 750 ms timeout;
  `text/uri-list`, quoted, and escaped existing paths normalize to local
  paths, clipboard images (png/jpeg/webp/gif) are saved to a 0600 temporary
  file and their path is inserted into the prompt, and bracketed paste text
  keeps its newlines.
- TUI slash commands (workspace): `/resume` opens the session picker to pick
  and restore a session, alongside `/new`, `/model`, `/open [DIR]`, `/help`,
  and `/quit`; active sessions lazily load DSH descriptors via
  `commands/list` and run matching commands through `commands/execute` with
  result notices, while unknown `/...` input (including absolute paths) stays
  a normal prompt. Matching commands and descriptions appear in the fixed
  line above the prompt.
- TUI fixed status line above the prompt: shows the current model/bot with
  `Generating…` while a run is active, or slash-command hints when the prompt
  starts with `/`; the per-message and collapsed-thinking generating labels
  move here.
- TUI workspace mode (default for `bot-glance --tui [DIR]`): opens the
  current directory (or an explicit directory with `~`/relative expansion and
  exit-code-2 validation) as a workspace over the native DSH client with an
  opencode-layout home screen (no top bar, 75-column centered prompt,
  directory/footer hints, bottom-right version, own six-line ASCII-art logo,
  bottom-left Chat/Bot toggle), direct conversation
  flow, `models/catalog` model picker (`Ctrl+G`), new session (`Ctrl+N`) and
  session restore (`Ctrl+S`/sidebar via `session/follow`), workspace grouping
  with an **Unclassified** group, `workspace/create` confirmation when opening
  an unregistered directory (declining keeps the session unclassified),
  `$events` approvals/questions through `$events/result`, cancel/reload/refresh
  controls, clickable footer mode chips, a collapsed transcript (system
  prompts, context injections, thinking, tool calls/results in low-contrast
  one-line rows; agent replies visible; code edits preview at most five diff
  lines with LCS +/- coloring), and click-to-expand/collapse on every folded
  row and code-edit card. Workspace mode reads DSH
  credentials read-only (no new cookie persisted) and does not block startup
  when DS-Bot binding fails; Bot mode shows a mode-switchable config error.
- TUI home branding and mode switch placement: replaced the
  opencode-reminiscent wordmark with bot-glance's own six-line ASCII-art
  `bot-glance` logo in accent color; moved the home mode switch to a two-segment
  `Chat / Bot` toggle at the bottom-left (`x=2`, `height-2`) aligned with the
  bottom-right version number (same row, two-column insets), removed the
  redundant prompt-meta mode-switch hit region and home `Ctrl+T Bot` footer
  hint, and kept the clickable footer mode chip in session/Bot views.
- TUI transcript folding (workspace mode): parse real DSH events into
  `NativeEntryMeta` kinds (system prompt, context injection, thinking, merged
  tool call/result, code edit diff); collapse system/context/thinking/tool rows
  by default in faint/muted text and keep agent replies visible; preview code
  edits to at most five diff lines; click any collapsible row or code-edit
  card to toggle expansion. Reasoning streaming (`reasoning-delta`) and DSH
  `meta.diffs` / write-edit argument fallbacks are handled.
- TUI mouse support in both modes: wheel scrolling (conversation/sidebar/help/
  pickers), clicking sidebar bots/workspaces/sessions/New session, mode/model
  buttons, multiline prompt caret placement, modal choices/buttons, and
  backdrop/scrim dismissal; terminal entry enables mouse capture and requests
  kitty keyboard-protocol disambiguation (so Shift/Ctrl+Enter and Ctrl+T/Ctrl+M
  are distinct on supporting terminals), and every restore path pops keyboard
  flags and disables mouse capture. Mode switching is bound to `Ctrl+T` (with
  `Ctrl+M` kept as an alias when the terminal reports it distinctly), plus the
  clickable footer/meta buttons.

- TUI (Bot mode): opencode-aligned main chat interface in the existing lightweight
  ratatui renderer — no top status bar; 2-column chat margins; the earlier
  left bot sidebar restored (16/20/24 columns from 48/60/72 columns, raised
  surface, selected bot name/status, `Bots` section, two-line bot rows,
  connection/endpoint footer) with `Ctrl+B` show/hide; a `┃`/`╹▀` bordered prompt box on `raised.high` with top padding,
  growing multiline textarea (`max(H/3, 6)` rows), meta row
  (`bot · status  DS-Bot`) and a muted placeholder; a one-line footer with
  connection info left and opencode-style key hints (bright keys, muted
  actions) right; full-width raised user message blocks with a heavy accent
  left border and one blank row above/below; 3-column-indented assistant
  Markdown with a `bot · DS-Bot` / `bot · Generating…` meta line; muted
  system and error rows.
- TUI multiline input: `Shift+Enter`/`Ctrl+Enter`/`Alt+Enter`/`Ctrl+J`
  insert a newline while plain `Enter` still sends; a custom
  `MultilineInput` handles UTF-8-safe cursor movement across wrapped visual
  lines (`↑`/`↓`, `Home`/`End`), backspace across newlines, and bracketed
  paste preserving newlines (never triggering send); the prompt height grows
  with wrapped rows and keeps the cursor row visible. Modal custom answers
  keep their single-line `tui-input` editor.

- Terminal UI (`bot-glance --tui`): a Rust (`ratatui`/`crossterm`/`tui-input`)
  foreground chat with native workspace mode plus Bot mode over the DS-Bot
  local API (switchable with `Ctrl+T`) with bot selection and local
  status, SSE streaming replies, paged bot history, approval/question modals,
  run cancel and `Last-Event-ID` resume, zh-CN/en i18n, and terminal restore
  with cursor Show, signal handling and best-effort panic recovery. `--tui`
  runs before GTK/WebKit initialization, needs no display server, coexists
  with the desktop daemon, and reads configuration read-only with
  env/candidate-DSH-home fallback when `config.toml` is missing.
- Ghostty OSC 7501 program status (`app=bot-glance`): `idle`/`working`/
  `blocked`/`done`/`error` with blocked kinds, latch/terminal persistence and
  dedupe, UTF-8 sanitization and size limits, TTY + `BOT_GLANCE_PROGRAM_STATUS`
  gating (default on; exact truthy values without trimming), no capability
  probe and no `state=clear` on exit.
- DS-Bot local API client extension (`src/ds_bot.rs`): health/bots, history
  paging, incremental SSE decoder and run-event model, streaming send,
  `GET /v1/runs/{id}/events` resume, run lookup, cancel and respond; existing
  `list_bots`/`send_message` behavior is preserved.
- i18n `tui` group (zh-CN/en) and `src/tui/**` dependency-boundary checks
  (no GTK/WebKit/UI-layer imports).
- TUI Markdown rendering for every message (user/assistant/system/error,
  history and streaming) via `tui-markdown 0.3.15` with syntect code
  highlighting, palette-driven styles, and conversation-width tables;
  fenced `mermaid` blocks render as syntax-highlighted code.
- TUI rendering cache and redraw throttling: per-entry rendered lines keyed
  by text, streaming flag, width, theme mode and `NO_COLOR`, so only the
  streaming entry re-renders while it changes; the event loop redraws only
  after bridge events, keys, paste or resize and uses a 16 ms poll during an
  active run (100 ms idle) instead of redrawing at 10 Hz.

### Changed

- TUI rebuilt to the final opencode-style layout: per-entry revision-keyed
  render cache with viewport slicing, palette/theme toggle, leader hints
  and completion status in the fixed status row, and assistant Markdown
  rendered for every visible message.
- Desktop pet physics: raised drag and throw thresholds so ordinary drags
  and tiny slings no longer trigger stray throws; Big Bang and popup
  surfaces became borderless and icon-first, with full-bleed host polish.
- TUI palette and rendering: the semantic dark/light palettes now mirror
  opencode's `opencode` theme tokens (page `#080808` / `raised.base` /
  `raised.high` / `raised.max`, border, accent and semantic colors, plus a
  bright primary text token); all TUI surfaces, modals, Help, footer hints
  and config-error pages use it, with `NO_COLOR` resetting every foreground
  and background. Conversation rows are pre-wrapped span-by-span
  (`wrap_line_spans`/`wrapped_lines`) so wrapped user blocks keep their
  border and full-width raised background and wrapped assistant lines keep
  their 3-column indent; the per-entry render cache also keys on the bot
  meta label.
- Dependencies: add `ratatui 0.30.2` (with `unstable-rendered-line-info`),
  `crossterm 0.29`, `tui-input 0.15.6`, `tui-markdown 0.3.15` (default
  `highlight-code`/syntect), `indexmap 2`, `regex 1`, `unicode-segmentation 1`
  and the `reqwest` `stream` feature; no new C system libraries (syntect's onig
  engine compiles from bundled C sources without system libraries) or Node
  runtime.
- Single-instance routing applies to the desktop daemon and existing CLI
  flags; `--tui` must be the sole first argument and runs as a separate
  foreground terminal mode.
- Docs: document the terminal UI contract, Markdown rendering, DS-Bot API mapping, OSC 7501,
  configuration/environment
  behavior and limitations in SPEC, CONFIGURATION, GUIDE, ARCHITECTURE and both
  READMEs.

### Fixed

- TUI sidebar opening no longer leaves white padding at the bottom of the
  terminal; Bot and Workspace views fill the full terminal width and rows.
- DS-Bot `group_relay` turns no longer raise false completion notifications.
- Desktop pet speech bubble is drawn above the sprite head instead of being
  clipped behind it.
- GUI/popup QA defects fixed, including IME Enter preedit handling and
  full-bleed DS-Bot settings without background bleed-through; TUI QA
  security/performance/UX findings addressed and the TUI editor, clipboard
  and file guards hardened (unused crates pruned).
- TUI Ctrl+C now stops an active generation on the first press in both modes
  and exits with code 130 on the next press (or when idle), instead of
  quitting immediately and leaving the server run alive.
- TUI transcript auto-follow: returning to the bottom through wheel/arrow/
  PageDown/Ctrl+End, a resize clamp, or a short list previously disabled by
  Up re-engages follow so newly streamed rows stay visible.
- TUI layout/docs: Help text and both READMEs/SPEC/GUIDE/CONFIGURATION/
  ARCHITECTURE now describe the opencode-aligned chat layout, multiline
  input and `Ctrl+B` sidebar behavior; sidebar headers truncate long status
  text instead of overflowing, and `Ctrl+B`/`Esc` overlay handling keeps
  typed input from leaking behind the narrow-terminal sidebar.
- TUI history: keep multi-block replies and cross-part messages that share an
  event `seq`, render text-less structured `answer`/`event`/`post` rows and
  attachment-only rows, request `limit=200`, increment the epoch on `Ctrl+L`
  reloads to drop in-flight history responses, and anchor conversation
  scrolling by real wrapped line counts.
- TUI runs: handle `needs_verification` as a terminal failure with its server
  error, keep `Last-Event-ID` at the last parsed frame, query run state before
  every resume retry, bound non-2xx error-body reads, abort finished cancel
  streams, clear stuck respond submit locks when pending changes, preserve a
  resumable interrupted phase on late respond results, and defer bot switching
  when a catalog refresh drops the selected bot during an active run.
- TUI Markdown: hide heading `#` markers, draw unordered list bullets as `•`,
  and keep single newlines as separate lines instead of folding them into
  spaces.
- TUI rendering/input/terminal: avoid panics in small Help/modal layouts, use
  ratatui word-wrapped line counts for scroll/modal sizing, keep the selected
  bot status visible on narrow layouts, sanitize/redact server/config fields
  and strip endpoint userinfo, show connection/history errors at the visible
  bottom, give modals keyboard priority over Help, enable bracketed paste as
  single-line insertion, and limit terminal panic-hook restore to the main
  thread.
- Read-only TUI config now uses a single read path without TOCTOU creation;
  module boundaries also guard `ds_bot` and `i18n` domain modules.

## [1.2.0] - 2026-12-22

### Added

- Settings page: bind DS-Bot from a dropdown fed by DS-Bot's `GET /v1/bots`
  (via the new `/api/bot-glance/ds-bot/bots` host route), with a refresh
  action, current-value fallback and inline localized API errors; choosing a
  bot saves its id.
- Clipboard image paste: the WebKit shell reads images from the GTK clipboard
  when WebKitGTK omits image files from paste events and delivers a synthetic
  paste with the PNG file to the DSH conversation.
- Bridge: hot-reload the prompt routing when configuration changes, including
  the DS-Bot binding, default working directory and session rollover; endpoint
  discovery now honors `DS_BOT_API_ENDPOINT` and falls back across DSH home
  locations (`~/.local/share/dsh`, `~/.dsh`, `~/.ds-bot`).

### Changed

- Opening a session from a toast, the tray or `--open-session` now uses the DSH
  0.3 `ctx.uiWorkspace.openSession` SPA entry (exposed by the settings plugin
  as `window.__botGlanceOpenSession`) instead of reloading the whole WebView;
  older DSH versions still fall back to the localStorage + reload path.
- Docs: point project guidance at the monorepo `docs/bot-glance/` docs and
  installed DSH sources, record the host `herd restart dsh-web` service rule,
  and document the new binding and bot picker behavior.

### Fixed

- DS-Bot binding no longer silently falls back to a new native session when the
  endpoint or token is missing/invalid; quick prompts now report the specific
  localized error and configuration changes apply immediately.
- DS-Bot settings dialog: synchronize its `settings-theme` stylesheet with the
  active bot-glance theme on theme switches and dialog reopen (DS-Bot 0.4.15
  no longer leaves the settings shell on a stale theme).
- DS-Bot binding: reject invalid local endpoints and report missing endpoints
  or tokens with actionable guidance.

## [1.1.0] - 2026-12-21

### Added

- Settings page: pick a base16/base24 color scheme (11 presets plus custom
  colors) with live preview; it is applied to the DSH WebUI through DSH's
  official `ctx.theme.overrideTokens` layer and adapts to light/dark mode.
- DS Bot integration: binding the desktop companion to a DS-Bot bot sends all
  quick prompts to the bot's `POST /v1/bots/{id}/messages` API, and the
  settings page shows the binding switch only when `ds-bot` is installed.
- DS Bot theme takeover (`client.dsbot.js` chunk): the chosen scheme is
  registered over DS Bot's built-in themes through `window.dshBot`, DS Bot's
  own theme/accent controls are hidden behind a one-line note that jumps to
  the Desktop Companion page, and the "DSH default" scheme restores DS Bot's
  stock DeepSeek look.
- Settings page: automatic save — switches, choices and scheme cards save
  immediately, sliders/text wait for the user to pause; no Save or Reload
  buttons, and the language change refreshes the page immediately.

### Changed

- Settings page: enum fields use DSH's own capsule dropdown (`Menu`) instead
  of a native `<select>`; the color depth is a clickable `BASE24`/`BASE16`
  badge on the selected scheme card.
- WebView: fixes the DSH dropdown popover being misplaced across sections
  under WebKitGTK.
- Idle animation: steady idle state and lower-frequency cooldown interludes.
- Plugin refresh: after the bundled plugin copy replaces the installed one,
  the already-open page is reloaded in place; the installer subprocess only
  uses the system/Guix `pnpm`, never the app-private `.local/bin` shim.
- Desktop companion: while bound to DS-Bot, the quick-prompt panel and the
  pet menu hide their New chat action, because DS-Bot owns session creation.
- License: the project moved from MIT to MITNC-1.0.

### Fixed

- Settings page: switching the interface language explicitly now refreshes
  the page immediately instead of waiting for a reload.

## [1.0.1] - 2026-12-19

First release from the `ShineBreaker/monorepo` repository. Application behavior
is identical to 1.0.0.

### Changed

- The source moved to `apps/agents/bot-glance` in `ShineBreaker/monorepo`;
  releases are published from the monorepo and tagged `bot-glance-v*`.
- The Guix package definition moved to the monorepo root
  (`modules/monorepo/packages/bot-glance.scm`); it still reads the version from
  `Cargo.toml`.
- Release workflow: the CI check-out now initializes a SHA-256 repository.

### Fixed

- `justfile`: detecting Guix no longer spawns an interactive shell.

## [1.0.0] - 2026-12-18 (dsh-glance pre-split)

### Added

- Native GTK4 + `gtk4-layer-shell` Wayland companion: an always-on floating badge
  and an animated desktop pet with VP9-alpha GStreamer playback, physics-based
  drag and throw, sleep mode, click reactions, multi-pet support, live status
  bubbles and Wayland input-region shaping.
- On-demand WebKitGTK 6.0 main workspace window with frosted-glass blur
  (`ext-background-effect-v1` on GTK < 4.24 and native CSS `backdrop-filter`
  on GTK >= 4.24), lazy creation, hide-on-close and idle WebKit teardown.
- DeepSeek Harness connection bridge with session state tracking, native
  status toasts, quick prompt panel, file drop to start a session, and a
  `StatusNotifierItem` tray icon.
- Zero-dependency built-in DSH settings plugin (`bot-glance-dsh-plugin`) with the
  *Desktop Companion* settings page, live blur preview, pet picker and asset
  downloader, hot-reload configuration and automatic login sync.
- Bilingual English / 简体中文 UI, first-run five-step onboarding wizard,
  credential redaction and exclusive `0600` private config writes.
- Release engineering: native builds outside Guix on modern Linux distributions,
  `.deb`, `.rpm` and AppImage release artifacts, automated CI verification and
  tag-driven GitHub Release pipeline.
- GNU Guix package definition, desktop entry, icons and reproducible manifest.

[Unreleased]: https://github.com/ShineBreaker/monorepo/compare/bot-glance-v1.3.2...HEAD
[1.3.2]: https://github.com/ShineBreaker/monorepo/compare/bot-glance-v1.3.1...bot-glance-v1.3.2
[1.3.1]: https://github.com/ShineBreaker/monorepo/compare/bot-glance-v1.3.0...bot-glance-v1.3.1
[1.3.0]: https://github.com/ShineBreaker/monorepo/compare/bot-glance-v1.2.0...bot-glance-v1.3.0
[1.2.0]: https://github.com/ShineBreaker/monorepo/compare/bot-glance-v1.1.0...bot-glance-v1.2.0
[1.1.0]: https://github.com/ShineBreaker/monorepo/compare/bot-glance-v1.0.1...bot-glance-v1.1.0
[1.0.1]: https://github.com/ShineBreaker/monorepo/compare/bot-glance-v1.0.0...bot-glance-v1.0.1
[1.0.0]: https://github.com/ShineBreaker/monorepo/releases/tag/bot-glance-v1.0.0

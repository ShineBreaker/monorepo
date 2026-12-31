# bot-glance

**BOT Glance** (`bot-glance`) is a dual-process native Wayland multi-backend AI desktop companion (Alma and DeepSeek Harness): a zero-GTK resident daemon (`bot-glance`) renders the compact Wayland Layer-Shell pet/badge via `libvpx` + Cairo/Pango and hosts backends, sockets and SNI tray, while an on-demand GTK4 UI binary (`bot-glance-ui`) handles Settings, Quick Prompt, Big Bang, Toasts and popups and exits 5 seconds after its last window closes. It opens the standalone DSH frontend through `dsh://` links.

UI/UX design follows the repository [global design guidelines](../../../docs/DESIGN.md); they take precedence over project-specific design rules.

## Workspace layout

- `crates/bot-glance-backend-api` — shared backend domain types, object-safe Port, lifecycle and adapter-owned config-schema contract. It depends on no application or adapter crate.
- `crates/bot-glance-backend-testkit` — shared black-box conformance assertions and `MockBackend` for manager/runtime tests. Use only as a dev-dependency.
- `crates/bot-glance-core` — GUI-free core library: private file writes, redaction, i18n, UI hint state, pet status/assets, and generic `BackendManager`. It must never depend on concrete adapter crates, GTK, WebKit, GStreamer, `gtk4-layer-shell`, or any TUI crate.
- `crates/bot-glance-dsh-adapter` and `crates/bot-glance-alma-adapter` — independent protocol and schema owners. Keep DSH connection options, retry, credentials, bridge, session tracking, deep links and DS-Bot in the DSH adapter; each depends on the shared backend API and core services, never on the other adapter.
- `crates/bot-glance-shared` — GUI-free shared domain crate (`config`, `ipc`, `debug`, `logging`, `dsh_frontend`, `window_types`, `work_phrases`, and pure-Rust `pet/*` physics/state/quota/lines/EBML-WebM demuxer) shared by the daemon and the on-demand UI binary. Must never depend on GTK, WebKit, GStreamer, `jieba-rs`, or `zstd`.
- `crates/bot-glance` — zero-GTK resident Wayland daemon (`bot-glance`): single-threaded Tokio runtime, native `wayland-client` + `zwlr_layer_shell_v1` + `wl_shm` + Cairo/Pango compact pet/badge renderer, single-threaded direct `libvpx` VP9-alpha player, `gio` D-Bus SNI tray on a dedicated thread, Linux `inotify` watcher, `bot-glance.sock` driver server, `control.sock` IPC server, and `dsh://` / `alma://` window launchers. Must never depend on GTK4, `gtk4-layer-shell`, GStreamer, WebKit, `jieba-rs`, or `zstd`.
- `crates/bot-glance-ui` — on-demand GTK4 UI binary (`bot-glance-ui`), spawned by `bot-glance` over `control.sock` with `GDK_DISABLE=gl,vulkan`, `GSK_RENDERER=cairo`, and `MALLOC_ARENA_MAX=2`, and auto-exiting 5 s after the last window closes: redesigned 5-page Settings Center (`docs/DESIGN.md` compliant, with embedded Petdex and Portrait subviews), Quick Prompt, Big Bang (zero-heap static BiMM tokenizer), Toasts, context menus, meme picker, about dialog, and HTTPS pet-asset downloader.
- `plugins/bot-glance-alma-plugin` & `plugins/bot-glance-dsh-plugin` — bundled Alma and DSH driver plugins sharing `plugins/shared/bot-glance-driver-client.mjs`; `bot-glance-dsh-plugin` also owns DS Bot theme/UI adaptation (bot linking), while the DSH appearance plugin lives in `apps/agents/dsh-glance/`.
- `assets/`, `packaging/`, `scripts/`, `manifest.scm` — desktop entry/icons, deb/rpm/AppImage packaging, boundary/release/i18n checks, and the Guix development environment.

## Collaboration conventions

- Read this file, `crates/bot-glance/Cargo.toml`, and `docs/bot-glance/SPEC.md` (at the monorepo root) before changing the project. The specification is the sole engineering authority; follow its milestone order, acceptance gates, architecture, and commit messages without skipping stages. `docs/bot-glance/engineering/BOT_GLANCE_ARCHITECTURE.md` is the binding contract for the Workspace split and multi-backend evolution.
- Do not recreate or depend on the legacy `dsh-shell-proto` prototype; it is no longer part of the environment.
- Use direnv for the development environment, with `manifest.scm` as its Guix environment source. Run compilation, checks, tests, and the application through the recipes in `justfile`; `just ci` runs the full local gate (fmt-check, architecture/boundary checks, i18n, clippy, workspace tests, plugin tests, and `tooling/scripts/release.mjs check`).
- Add backends in a dedicated adapter crate that implements the shared `BackendPort` traits and config schema, then register it in `crates/bot-glance/src/main.rs::create_backend_registry`. Register optional window launchers in `configured_window_router` in the same file. See [the adapter workflow](../../../docs/bot-glance/DEVELOPMENT.md#add-a-backend). Read only the adapter’s own table via `BackendsConfig::adapter_values`; never pass the application `Config` into a Port or manager. Do not add concrete-backend dependencies or branches to API/core/`BackendManager`; adapters must not depend on one another. Let the registry drive subscriptions and reconnect; do not add a per-backend event pump. Reuse `bot-glance-backend-testkit` conformance assertions, keep extension ids canonical and config under `[backends.<id>]`, and keep window protocol details inside the launcher. Run `just ci bot-glance` and the root `just check` after backend-boundary changes.
- Naming is a clean switch (decision D24): use `~/.config/bot-glance` and `BOT_GLANCE_*` only; no legacy application config fallback. DSH may read the standalone frontend’s synchronized login files; see `docs/bot-glance/GUIDE.md`.
- Do not commit `references/`, `target/`, local configuration, credentials, tokens, or `web.json`.
- Before implementing DSH client behavior, inspect the real DSH client source from the installed `deepseek-harness-bin` (`@deepseek-ai/*` packages; a snapshot may live in the ignored `references/dsh/`), and record verified API details in the ignored `references/DSH_API_NOTES.md`.
- On this host, the `dsh web` service (port 3080) is managed by the Guix Shepherd user service `dsh-web`; restart it with `herd restart dsh-web` (check with `herd status dsh-web`, log at `~/.local/state/dsh/web.log`). Do not kill or restart it with ad-hoc process commands.

## Documentation and skills

- `docs/bot-glance/SPEC.md` — authoritative project specification and staged acceptance criteria; the other project docs live under `docs/bot-glance/`.
- Repository-root `.agents/skills/debug-main-window/` — main-window debugging handbook and gdb probe. Skills are shared and live at the repository root, never inside a project.

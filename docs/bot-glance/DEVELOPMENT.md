# Development & Verification

`bot-glance` builds with [GNU Guix](https://guix.gnu.org/) (`manifest.scm`, with the package definition in `modules/monorepo/packages/bot-glance.scm` at the monorepo root) for reproducible native dependencies or with a modern distribution toolchain directly. [`just`](https://github.com/casey/just) (`justfile`) is the unified task runner and auto-detects whether Guix should wrap commands. Release and versioning rules live in [`RELEASE.md`](RELEASE.md).

The repository is a Cargo Workspace:

- `crates/bot-glance-backend-api` — stable multi-backend Port, domain types and adapter config schema/validation contract.
- `crates/bot-glance-backend-testkit` — black-box Port contract assertions shared by every adapter. Use `MockBackend` in manager and desktop tests to exercise extension ids without a network or desktop session. Only the API is a workspace dependency.
- `crates/bot-glance-core` — GUI-free core library (`security`, `i18n`, `ui_state`, `status`, `pet`, `pet_assets`, `backend`); the manager depends only on shared Port types.
- `crates/bot-glance-dsh-adapter` and `crates/bot-glance-alma-adapter` — independent protocol translation and adapter-owned config schema crates; neither depends on the other. The DSH adapter owns `DshConfig`, retry, auth, the DSH bridge, DS-Bot, deep links and session tracking.
- `crates/bot-glance-shared` — GUI-free shared domain crate (`config`, `ipc`, `debug`, `logging`, `dsh_frontend`, `window_types`, `work_phrases`, and pure-Rust `pet/*` physics/state/quota/lines/WebM demuxer).
- `crates/bot-glance` — zero-GTK resident Wayland daemon (`bot-glance`): native `wayland-client` Layer-Shell pet/badge renderer, single-threaded `libvpx` VP9-alpha player, `gio` SNI tray, `inotify` watcher, `bot-glance.sock` driver server, `control.sock` IPC server, single-threaded Tokio multi-backend runtime, and `dsh://` / `alma://` window launchers.
- `crates/bot-glance-ui` — on-demand GTK4 UI binary (`bot-glance-ui`), spawned over `control.sock` and exiting after five idle seconds (no windows, pending submissions or downloads): 5-page Settings Center (with embedded Petdex and Portrait subviews), Quick Prompt, Big Bang (BiMM tokenizer with a static dictionary and per-request buffers), Toasts, context menus, meme picker, about card, and HTTPS asset downloader.
- `apps/agents/dsh-glance/plugins/` — the DSH appearance plugin (DSH frontend only); DS Bot theme and UI adaptation belongs to `plugins/bot-glance-dsh-plugin/` in this project (bot linking).
- `plugins/bot-glance-alma-plugin` — zero-third-party-dependency Alma bridge (`manifest.json` + `main.ts`), exposing `pet_notify` / `pet_express` / `pet_toast` to Alma bots and sending them over the unified driver protocol ([DRIVER.md](DRIVER.md)); it runs on Alma's bundled Bun. `plugins/bot-glance-dsh-plugin` carries the DSH host half of the same client (`lib/index.js`), and both plugins hold byte-identical copies of `plugins/shared/bot-glance-driver-client.mjs` (checked by `scripts/check-driver-client.mjs`).

## Architecture Overview

See [Architecture Map](engineering/ARCHITECTURE.md) for module boundaries, state ownership, and data flow, [`BOT_GLANCE_ARCHITECTURE.md`](engineering/BOT_GLANCE_ARCHITECTURE.md) for the Workspace and multi-backend contract, and [`SPEC.md`](SPEC.md) for detailed protocol contracts. The terminal interface is a separate top-level project at [`apps/agents/dsh-tui/`](../../apps/agents/dsh-tui/README.md) with its own [development guide](../dsh-tui/DEVELOPMENT.md); `bot-glance` no longer ships a TUI.

### Add a backend

1. Add a `crates/bot-glance-<id>-adapter` workspace member and a dependency in the desktop manifest. Implement `BackendAdapter`, `BotClient` and `PluginInstaller`. Declare capabilities and a schema in the adapter. Keep protocol, authentication, retries, pagination and resource ownership there. Unsupported operations must report a domain error rather than pretend success.
2. In `crates/bot-glance/src/main.rs`, use `create_backend_registry` to pass only `BackendsConfig::adapter_values(id)` to the adapter and wrap the validated instance in `BackendRegistration`. Do not fork the manager, event pump, settings dispatch or configuration parser. Repeated shutdown and a subsequent subscription must work.
3. Only for a desktop target, implement `BackendWindowLauncher` in `src/window_router/` of the desktop crate, declare the module and register it in `build_window_router`. Override `event_conversation` only if the backend defines additional event-id semantics. Never treat a manually selected, uncached Bot id as a conversation id.
4. Exercise a local fixture with `bot_glance_backend_testkit::assert_backend_conformance`. From the repository root run `just ci bot-glance` and `just check`. Use the [architecture map](engineering/ARCHITECTURE.md) for ownership and capabilities.

## Local `dsh web` service

On this host the `dsh web` server (port 3080) is a Guix Shepherd user service named `dsh-web`. Restart it with `herd restart dsh-web` (not `kill`/`pkill`), inspect it with `herd status dsh-web`, and read its log at `~/.local/state/dsh/web.log`. DSH appearance plugin changes belong to `dsh-glance` and follow that project’s install/restart workflow.

## Environment Setup

Guix developers can use direnv or `just env-shell`:

```sh
direnv allow                  # Automatically loads manifest.scm (or run: just env-shell)
just env-probe                # Inspect rustc, cargo, clippy, gtk4, layer-shell
```

On a non-Guix system (Ubuntu 26.04, Fedora 43/44, ...) install the native dependencies and Rust 1.96+ stable from [`docs/bot-glance/RELEASE.md`](RELEASE.md). With no `guix` command on `PATH`, `just` uses the system toolchain directly; set `BOT_GLANCE_NO_GUIX=1` to force this on a Guix machine.

## Common Commands

```sh
just ci                        # Full local gate: fmt-check + arch + i18n + clippy + workspace tests + plugin tests + release check
just code-verify               # fmt-check + arch/i18n + clippy + tests + check
just code-arch                 # Module boundaries + private-write contract + i18n checks
just code-lint                 # Clippy with -D warnings
just code-test                 # Run all Rust workspace tests
just code-fmt                  # Format Rust sources
just app-build                 # Build both release binaries under target/release/
just app-run [ARGS...]         # Build debug and run outside guix shell; --debug enables diagnostic logging
just app-run-release [ARGS]    # Build release in Guix and run outside guix shell
just app-debug [ARGS...]       # Run release with BOT_GLANCE_DEBUG=1 (outside guix shell)
just pkg-build                 # Build Guix package via modules/monorepo/packages/bot-glance.scm
just pkg-install               # Install into current Guix profile
just pkg-deb                   # Build a .deb on Ubuntu 26.04
just pkg-rpm                   # Build an .rpm on Fedora 44
just pkg-appimage              # Build an AppImage on Ubuntu 26.04
just release-check             # Verify workspace version across Cargo.toml/Cargo.lock/plugins
just release-bump X.Y.Z        # Synchronize workspace version, plugins and Cargo.lock
just test-plugin               # Bundled Alma plugin contract tests + i18n self-test
```

Plugin tests and the release metadata checker (also used by CI):

```sh
just test-plugin              # node --test plugins/bot-glance-alma-plugin/test/*.test.mjs + i18n self-test
node ../../../tooling/scripts/release.mjs check --tag vX.Y.Z
```

The standalone WebKit workspace is owned by `dsh-glance`. Neither `dsh-webview` nor `blur-fallback` is a daemon feature. Use `just code-arch` for dependency boundaries.

## Code Quality Gates

- **Clippy lints (workspace `Cargo.toml` `[workspace.lints.clippy]`)**: Denies `undocumented_unsafe_blocks`, `missing_safety_doc`, `allow_attributes_without_reason`, `dbg_macro`, `await_holding_lock`, and `fn_params_excessive_bools` (`clippy.toml` allows `unwrap`/`expect`/`println` in tests).
- **Workspace boundaries (`scripts/check-module-boundaries.mjs`)**: Enforces one-way backend crate dependencies (API/core do not depend on concrete adapters, adapter crates cannot depend on one another, and the conformance testkit depends on the shared API), keeps `BackendManager` on `BackendPort`, rejects concrete id branches in the generic window router and runtime as well as application config in core, prevents core from importing GUI/WebKit/GStreamer/TUI dependencies, prevents desktop domain modules (`pet/{config,flow,geometry,physics,watch}.rs`) from depending back on GTK/WebKit/GLib/GIO/`gtk4-layer-shell`/widget/main_window/tray, and rejects `tui/` remnants. The gate rejects DSH protocol modules in core and direct HTTP/WS client dependencies in API/core.
- **Private file writes (`scripts/check-private-write-contract.mjs`)**: Enforces exclusive `0600` temp-file creation, sync, atomic rename, and failure cleanup across Rust and JS config/credential writers.
- **i18n guard (`tooling/scripts/check-i18n.mjs`, shared)**: Verifies bilingual dictionary key/placeholder parity across Rust (`crates/bot-glance-core/src/i18n/locales`, 5 groups × 2 locales, no `tui` group) and blocks hardcoded user-facing strings (with exact allowlist entries in `scripts/i18n-allowlist.json`). The project-specific paths, ownership groups and brand names live in `scripts/i18n.json`. DSH plugin localization is checked by the standalone `dsh-glance` project.

### Rust test coverage

The offline workspace tests cover config/defaults and `Config::save_full`, shared private writes, DSH auth/permissions, retry backoff, DSH client and mux subscribe/observe/fallback, session tracking, DS-Bot mock HTTP/SSE, UI hint state, work-state reduction, pet assets/JSONC, shared backend schema rules and DSH/Alma Port conformance, separate `BackendManager` registration/subscription tests, DSH bridge and Alma HTTP/WS/Unix-socket adapters with mock servers, plus desktop companion/widget behavior and generic `BackendWindowRouter` target dispatch. The ordinary gate does not run ignored graphical tests or the live DSH test.

## Isolated desktop checks

From the application directory, use a local 640×360 VP9-alpha idle clip. Choose a **new** output directory with a short absolute path. Run baselines sequentially and avoid concurrent compilation. Python 3 with Pillow, user/network/PID namespaces, dbus-run-session, sway, grim, wlrctl, wtype, wl-clipboard, ffprobe and ldd are required. No personal account or desktop is needed.

~~~sh
just measure-wayland /path/to/idle.webm /short/path/new-run
# Test a previously built pair without rebuilding it:
python3 -B scripts/measure-wayland.py /path/to/release /path/to/idle.webm /short/path/other-run
~~~

Compare the clip and binary hashes in results.json, frame differences before and after sampling, and both settings and Big Bang screenshots. Check the actual clipboard words: a visible empty panel is not a successful paste. Window cycles must keep a single UI PID through the grace period, then release it without a panic. PSS and RSS are in KiB. CPU is based on process ticks with a single logical CPU as 100%. The default latency series records 20 successful status outputs; client and cold mean with and without a running daemon, not warm vs. cold OS caches.

For developer tests, `just test-live` requires a **private** headless Sway with two adjacent outputs, private D-Bus, HOME and XDG directories under the isolated runtime, WLR_BACKENDS=headless and BOT_GLANCE_PRIVATE_SWAY=1. The ignored GTK tests need separate fresh Xvfb processes with BOT_GLANCE_UI_TEST_HOME set to the temporary HOME. Never run these against a personal desktop or DSH instance.

## CI & Release

The monorepo's central CI runs `just ci bot-glance` on pushes and pull requests that touch this directory or its registered watch paths (`docs/bot-glance`, `modules/monorepo/packages/bot-glance.scm`), using Ubuntu 26.04 system packages (no Guix). Pushing a `bot-glance-v*` tag is routed by the central Release workflow and publishes `.deb`, `.rpm`, `.AppImage`, source archive and `SHA256SUMS` assets; see [`docs/bot-glance/RELEASE.md`](RELEASE.md) for the complete procedure. The standalone `dsh-tui` project has its own lightweight `rust` CI profile and source-only `dsh-tui-v*` release profile.

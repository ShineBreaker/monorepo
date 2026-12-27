# Development & Verification

`bot-glance` builds with [GNU Guix](https://guix.gnu.org/) (`manifest.scm`, with the package definition in `modules/monorepo/packages/bot-glance.scm` at the monorepo root) for reproducible native dependencies or with a modern distribution toolchain directly. [`just`](https://github.com/casey/just) (`justfile`) is the unified task runner and auto-detects whether Guix should wrap commands. Release and versioning rules live in [`RELEASE.md`](RELEASE.md).

The repository is a Cargo Workspace:

- `crates/bot-glance-core` — GUI-free core library (`config`, `auth`, `retry`, `dsh_client`, `session_tracker`, `ds_bot`, `i18n`, `onboarding`, `status`, `pet`, `pet_assets`, `backend`).
- `crates/bot-glance` — GTK4 desktop binary (`bot-glance`): pet/badge, tray, Quick Prompt, native settings, multi-backend runtime and the `dsh://` frontend launcher. The DSH WebKit6 frontend lives in `apps/agents/dsh-glance/`.
- `plugins/bot-glance-dsh-plugin` and `plugins/bot-glance-dsbot-plugin` — bundled pure-JS DSH plugins. The DSH appearance plugin keeps only 7 appearance fields plus `launch-url` sync; the DS-Bot adapter keeps the DS-Bot settings sheet styling.
- `plugins/bot-glance-alma-plugin` — zero-third-party-dependency Alma bridge (`manifest.json` + `main.ts`), exposing `pet_notify` / `pet_express` to Alma bots and translating them to core `PetAction::{Say, Emote, Remind}`; it runs on Alma's bundled Bun.

## Architecture Overview

See [Architecture Map](engineering/ARCHITECTURE.md) for module boundaries, state ownership, and data flow, [`BOT_GLANCE_ARCHITECTURE.md`](engineering/BOT_GLANCE_ARCHITECTURE.md) for the Workspace and multi-backend contract, and [`SPEC.md`](SPEC.md) for detailed protocol contracts. The terminal interface is a separate top-level project at [`apps/agents/dsh-tui/`](../../apps/agents/dsh-tui/README.md) with its own [development guide](../dsh-tui/DEVELOPMENT.md); `bot-glance` no longer ships a TUI.

## Local `dsh web` service

On this host the `dsh web` server (port 3080) is a Guix Shepherd user service named `dsh-web`. Restart it with `herd restart dsh-web` (not `kill`/`pkill`), inspect it with `herd status dsh-web`, and read its log at `~/.local/state/dsh/web.log`. Restart it after updating the installed `bot-glance-dsh-plugin` so the host plugin routes (`/api/bot-glance/*`) reload.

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
just app-build                 # Build release binary (target/release/bot-glance)
just app-run [ARGS...]         # Build debug and run outside guix shell; --debug sets BOT_GLANCE_DEBUG=1 --open-main
just app-run-release [ARGS]    # Build release in Guix and run outside guix shell
just app-debug [ARGS...]       # Run release with BOT_GLANCE_DEBUG=1 (outside guix shell)
just pkg-build                 # Build Guix package via modules/monorepo/packages/bot-glance.scm
just pkg-install               # Install into current Guix profile
just pkg-deb                   # Build a .deb on Ubuntu 26.04
just pkg-rpm                   # Build an .rpm on Fedora 44
just pkg-appimage              # Build an AppImage on Ubuntu 26.04
just release-check             # Verify workspace version across Cargo.toml/Cargo.lock/plugins
just release-bump X.Y.Z        # Synchronize workspace version, plugins and Cargo.lock
just test-plugin               # All three bundled plugins' contract tests + i18n self-test
```

Plugin tests and the release metadata checker (also used by CI):

```sh
just test-plugin              # node --test plugins/bot-glance-{dsh,dsbot,alma}-plugin/test/*.test.mjs + i18n self-test
node scripts/release.mjs check --tag vX.Y.Z
```

The `dsh-webview` feature was removed together with the WebKit frontend split into `dsh-glance`.

```sh
cargo check -p bot-glance --no-default-features --features blur-fallback
```

## Code Quality Gates

- **Clippy lints (workspace `Cargo.toml` `[workspace.lints.clippy]`)**: Denies `undocumented_unsafe_blocks`, `missing_safety_doc`, `allow_attributes_without_reason`, `dbg_macro`, `await_holding_lock`, and `fn_params_excessive_bools` (`clippy.toml` allows `unwrap`/`expect`/`println` in tests).
- **Workspace boundaries (`scripts/check-module-boundaries.mjs`)**: Enforces that `crates/bot-glance-core` has zero GTK/WebKit/GStreamer/UI/TUI dependencies and source references, that desktop domain modules (`pet/{config,flow,geometry,physics,watch}.rs`) never depend back on GTK/WebKit/GLib/GIO/`gtk4-layer-shell`/widget/main_window/tray, and that the workspace has no `tui/` directory, TUI dependency, TUI i18n catalog or `crate::tui` references.
- **Private file writes (`scripts/check-private-write-contract.mjs`)**: Enforces exclusive `0600` temp-file creation, sync, atomic rename, and failure cleanup across Rust and JS config/credential writers.
- **i18n guard (`scripts/check-i18n.mjs`)**: Verifies bilingual dictionary key/placeholder parity across Rust (`crates/bot-glance-core/src/i18n/locales`, 5 groups × 2 locales, no `tui` group) and the plugin, validates `schema.js` metadata keys, and blocks hardcoded user-facing strings (with exact allowlist entries in `scripts/i18n-allowlist.json`).

### Rust test coverage

The offline workspace tests cover `bot-glance-core` domain logic (config/defaults including `[backends]` and `Config::save_full`, auth/permissions, retry backoff, DSH client and mux subscribe/observe/fallback, session tracker events, DS-Bot mock HTTP/SSE, onboarding probe/install/refresh, work-state reduction, pet assets/JSONC, backend contracts, `BackendManager`, `DshBackend` event bridge, and `AlmaBackend` HTTP/WS/Unix-socket adapters with mock servers) and `bot-glance` desktop logic (companion widget, Quick Prompt target routing, pet physics/geometry/flow, tray menu visibility, native settings pages/model and loopback URL validation, file watch, debug flags, style and main-window state tests). Live Wayland/WebKit checks remain `#[ignore]` tests (`just test-live`, `just test-blur`).

## Live Desktop Testing

WebKit's bubblewrap (`bwrap`) sandbox fails inside `guix shell` or profiles where `GUIX_LOCPATH` points to a symlink (`…-profile/lib/locale`), because `bwrap 0.13.0` rejects bind-mounting over symlink targets. Packaged binaries resolve this in `wrap-program`, and the app resolves `GUIX_LOCPATH` symlinks at startup.

When running live Wayland tests (`just test-live`), run from a **non-Guix terminal**:

1. Save a valid launch line to a `0600` file and export `BOT_GLANCE_TEST_LAUNCH_URL_FILE=/path/to/file`.
2. Ensure `GUIX_LOCPATH` does not contain symlinked profile paths (e.g. `export GUIX_LOCPATH=$HOME/.guix-home/profile/lib/locale`).
3. Optionally export `BOT_GLANCE_TEST_PET_ASSETS=/path/to/pet-assets` (directory containing `config.jsonc` and `webm/`) to include desktop pet live tests; otherwise those tests report `skipped`.
4. Ensure the active workspace isn't covered by a fullscreen/direct-scanout window when running floating-widget screenshot tests.

```sh
just test-live
```

## CI & Release

The monorepo's central CI runs `just ci bot-glance` on pushes and pull requests that touch this directory or its registered watch paths (`docs/bot-glance`, `modules/monorepo/packages/bot-glance.scm`), using Ubuntu 26.04 system packages (no Guix). Pushing a `bot-glance-v*` tag is routed by the central Release workflow and publishes `.deb`, `.rpm`, `.AppImage`, source archive and `SHA256SUMS` assets; see [`docs/bot-glance/RELEASE.md`](RELEASE.md) for the complete procedure. The standalone `dsh-tui` project has its own lightweight `rust` CI profile and source-only `dsh-tui-v*` release profile.

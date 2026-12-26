# Development & Verification

`dsh-glance` builds with [GNU Guix](https://guix.gnu.org/) (`manifest.scm`, with the package definition in `modules/monorepo/packages/dsh-glance.scm` at the monorepo root) for reproducible native dependencies or with a modern distribution toolchain directly. [`just`](https://github.com/casey/just) (`justfile`) is the unified task runner and auto-detects whether Guix should wrap commands. Release and versioning rules live in [`RELEASE.md`](RELEASE.md).

## Architecture Overview

See [Architecture Map](engineering/ARCHITECTURE.md) for module boundaries, state ownership, and data flow, and [`SPEC.md`](SPEC.md) for detailed protocol contracts.

## Local `dsh web` service

On this host the `dsh web` server (port 3080) is a Guix Shepherd user service named `dsh-web`. Restart it with `herd restart dsh-web` (not `kill`/`pkill`), inspect it with `herd status dsh-web`, and read its log at `~/.local/state/dsh/web.log`. Restart it after updating the installed `dsh-glance-plugin` so the host plugin routes (`/api/dsh-glance/*`) reload.

## Environment Setup

Guix developers can use direnv or `just env-shell`:

```sh
direnv allow                  # Automatically loads manifest.scm (or run: just env-shell)
just env-probe                # Inspect rustc, cargo, clippy, gtk4, webkitgtk-6.0, layer-shell
```

On a non-Guix system (Ubuntu 26.04, Fedora 43/44, ...) install the native dependencies and Rust 1.96+ stable from [`docs/dsh-glance/RELEASE.md`](RELEASE.md). With no `guix` command on `PATH`, `just` uses the system toolchain directly; set `DSH_GLANCE_NO_GUIX=1` to force this on a Guix machine.

## Common Commands

```sh
just code-verify              # Full pre-commit gate: fmt-check + arch/i18n + clippy + tests + check
just code-arch                # Module boundaries + private-write contract + i18n checks
just code-lint                # Clippy with -D warnings
just code-test                # Run all Rust unit tests
just code-fmt                 # Format Rust sources
just app-build                # Build release binary (target/release/dsh-glance)
just app-run [ARGS...]        # Build debug and run outside guix shell; --debug sets DSH_GLANCE_DEBUG=1 --open-main
just app-run-release [ARGS]   # Build release in Guix and run outside guix shell
just app-debug [ARGS...]      # Run release with DSH_GLANCE_DEBUG=1 (outside guix shell)
just pkg-build                # Build Guix package via modules/monorepo/packages/dsh-glance.scm
just pkg-install              # Install into current Guix profile
just pkg-deb                  # Build a .deb on Ubuntu 26.04
just pkg-rpm                  # Build an .rpm on Fedora 44
just pkg-appimage             # Build an AppImage on Ubuntu 26.04
just release-check            # Verify version numbers across manifests
just release-bump X.Y.Z       # Synchronize version numbers and Cargo.lock
just test-plugin              # Both bundled plugins' contract tests + i18n self-test
```

Plugin tests and the release metadata checker (also used by CI):

```sh
just test-plugin              # node --test dsh-glance-plugin/test/*.test.mjs dsh-glance-dsbot-plugin/test/*.test.mjs + i18n self-test
node scripts/release.mjs check --tag vX.Y.Z
```

## Code Quality Gates

- **Clippy lints (`Cargo.toml`)**: Denies `undocumented_unsafe_blocks`, `missing_safety_doc`, `allow_attributes_without_reason`, `dbg_macro`, `await_holding_lock`, and `fn_params_excessive_bools` (`clippy.toml` allows `unwrap`/`expect`/`println` in tests).
- **Module boundaries (`scripts/check-module-boundaries.mjs`)**: Ensures 15 domain modules/files (`auth`, `config`, `retry`, `dsh_client`, `session_tracker`, `ds_bot`, `i18n/{mod,locale,message}`, `pet/{config,flow,geometry,physics,status,watch}`) never depend back on GTK/WebKit/GLib/GIO/`gtk4_layer_shell`/widget/pet/tray UI layers; it also recursively scans `src/tui/**/*.rs`, forbids those UI layers there, and restricts `crate::` imports to `ds_bot`/`config`/`i18n`/`auth`/`tui`.
- **Private file writes (`scripts/check-private-write-contract.mjs`)**: Enforces exclusive `0600` temp-file creation, sync, atomic rename, and failure cleanup across Rust and JS config/credential writers.
- **i18n guard (`scripts/check-i18n.mjs`)**: Verifies bilingual dictionary key/placeholder parity across Rust (`643` keys, 6 groups × 2 locales) and the plugin (`235` keys), validates `schema.js` metadata keys (`35` entries), checks `src/tui/**` ownership of the `tui.` prefix group, and blocks hardcoded user-facing strings (with exact allowlist entries in `scripts/i18n-allowlist.json`).

### TUI offline tests

The `--tui` terminal mode is covered by offline unit/integration tests that do not touch a real DS-Bot: `ds_bot.rs` mock `TcpListener` HTTP tests for health/bots/history/stream subscribe/respond/cancel and SSE decoding (including chunked UTF-8, comments, invalid UTF-8 replacement, explicit event ids, and error-body timeouts), `tui/bridge.rs` mock HTTP tests for stream parse-failure cursors, per-retry run lookup, `needs_verification` terminal mapping, and Respond/Cancel command dispatch, `tui/app.rs` state-machine tests (history keys/structured entries, reload epoch races, pending/respond transitions, deferred bot selection, OSC), `tui/osc7501.rs`/`status.rs` protocol tests, `tui/terminal.rs` restore/panic-hook tests, `tui/input.rs` CJK editing, and `tui/render.rs` `ratatui::backend::TestBackend` tests (80×24, tiny sizes with modal/Help open, word-wrapped line counts, status truncation, sanitization). PTY smoke and real-environment checks remain separate (`SPEC.md` §4.10).

## Live Desktop Testing

WebKit's bubblewrap (`bwrap`) sandbox fails inside `guix shell` or profiles where `GUIX_LOCPATH` points to a symlink (`…-profile/lib/locale`), because `bwrap 0.13.0` rejects bind-mounting over symlink targets. Packaged binaries resolve this in `wrap-program`, and the app resolves `GUIX_LOCPATH` symlinks at startup.

When running live Wayland tests (`just test-live`), run from a **non-Guix terminal**:

1. Save a valid launch line to a `0600` file and export `DSH_GLANCE_TEST_LAUNCH_URL_FILE=/path/to/file`.
2. Ensure `GUIX_LOCPATH` does not contain symlinked profile paths (e.g. `export GUIX_LOCPATH=$HOME/.guix-home/profile/lib/locale`).
3. Optionally export `DSH_GLANCE_TEST_PET_ASSETS=/path/to/pet-assets` (directory containing `config.jsonc` and `webm/`) to include desktop pet live tests; otherwise those tests report `skipped`.
4. Ensure the active workspace isn't covered by a fullscreen/direct-scanout window when running floating-widget screenshot tests.

```sh
just test-live
```

## CI & Release

The monorepo's central CI runs `just ci dsh-glance` on pushes and pull requests that touch this directory, using Ubuntu 26.04 system packages (no Guix). Pushing a `dsh-glance-v*` tag is routed by the central Release workflow and publishes `.deb`, `.rpm`, `.AppImage`, source archive and `SHA256SUMS` assets; see [`docs/dsh-glance/RELEASE.md`](RELEASE.md) for the complete procedure.

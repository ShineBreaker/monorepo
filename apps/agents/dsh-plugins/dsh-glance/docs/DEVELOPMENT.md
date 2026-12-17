# Development & Verification

`dsh-glance` uses [GNU Guix](https://guix.gnu.org/) (`manifest.scm` and `guix.scm`) for reproducible native dependencies and [`just`](https://github.com/casey/just) (`justfile`) as the unified task runner.

## Architecture Overview

See [Architecture Map](engineering/ARCHITECTURE.md) for module boundaries, state ownership, and data flow, and [`docs/SPEC.md`](SPEC.md) for detailed protocol contracts.

## Environment Setup

```sh
direnv allow                  # Automatically loads manifest.scm (or run: just env-shell)
just env-probe                # Inspect rustc, cargo, clippy, gtk4, webkitgtk-6.0, layer-shell
```

## Common Commands

```sh
just code-verify              # Full pre-commit gate: fmt-check + arch/i18n + clippy + tests + check
just code-arch                # Module boundaries + private-write contract + i18n checks
just code-lint                # Clippy with -D warnings
just code-test                # Run all Rust unit tests
just code-fmt                 # Format Rust sources
just app-build                # Build release binary (target/release/dsh-glance)
just app-run [ARGS...]        # Build debug in Guix and run outside guix shell
just app-run-release [ARGS]   # Build release in Guix and run outside guix shell
just app-debug [ARGS...]      # Run release with DSH_GLANCE_DEBUG=1 (outside guix shell)
just pkg-build                # Build Guix package via guix.scm
just pkg-install              # Install into current Guix profile
```

Plugin tests:

```sh
node --test dsh-glance-plugin/test
node scripts/check-i18n.mjs --self-test
```

## Code Quality Gates

- **Clippy lints (`Cargo.toml`)**: Denies `undocumented_unsafe_blocks`, `missing_safety_doc`, `allow_attributes_without_reason`, `dbg_macro`, `await_holding_lock`, and `fn_params_excessive_bools` (`clippy.toml` allows `unwrap`/`expect`/`println` in tests).
- **Module boundaries (`scripts/check-module-boundaries.mjs`)**: Ensures 11 domain modules (`auth`, `config`, `debug`, `dsh_client`, `file_watch`, `i18n`, `logging`, `onboarding`, `retry`, `session_tracker`, `style`) never depend back on GTK/WebKit/widget/pet/tray UI layers.
- **Private file writes (`scripts/check-private-write-contract.mjs`)**: Enforces exclusive `0600` temp-file creation, sync, atomic rename, and failure cleanup across Rust and JS config/credential writers.
- **i18n guard (`scripts/check-i18n.mjs`)**: Verifies bilingual dictionary key/placeholder parity across Rust (`267` keys) and the plugin (`177` keys), validates `schema.js` metadata keys, and blocks hardcoded user-facing strings (with exact allowlist entries in `scripts/i18n-allowlist.json`).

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

# Release & Versioning Policy

This document defines how `bot-glance` is versioned, built, verified and
released. It is the authoritative release policy for maintainers and
automation; `docs/bot-glance/SPEC.md` remains the authority for product behavior.

## Versioning

`bot-glance` follows [Semantic Versioning 2.0.0](https://semver.org/):

- `MAJOR` increments for incompatible changes to user-visible behavior, CLI
  flags, configuration files or the bundled Alma plugin contract.
- `MINOR` increments for backward-compatible features.
- `PATCH` increments for backward-compatible bug fixes.
- Pre-releases use a SemVer pre-release suffix such as `1.0.0-rc.1`. Build
  metadata (`+...`) is not used for releases and is rejected by the checker.

Rules:

- Git tags are `bot-glance-v` + the SemVer version (the monorepo prefixes
  every release tag with the project name): `bot-glance-v0.1.0`,
  `bot-glance-v1.0.0`, `bot-glance-v1.0.0-rc.1`. Annotated tags
  (`git tag -a`) are required. Legacy `dsh-glance-v*` tags keep their old
  prefix for history; after the rename and workspace split the clean-switch
  series restarted at `0.1.0` (D24).
- The workspace root `Cargo.toml` `[workspace.package].version` is the single
  source of truth. The following files must always carry the same version:
  - `Cargo.toml` (workspace root `[workspace.package].version`)
  - `Cargo.lock` entries for every workspace member
  - `plugins/bot-glance-alma-plugin/manifest.json`

  List each member explicitly in `workspace.members` and inherit the workspace
  version. The root release tool reads those manifests; the shared `tooling/scripts/release.mjs check`
  validates them against `cargo metadata --no-deps`. The Guix package definition
  (`modules/monorepo/packages/bot-glance.scm` in the monorepo root) reads the
  version from `Cargo.toml`'s `[workspace.package]`, so it carries no copy.
- The bundled `bot-glance-alma-plugin` follows the application version and has no
  independent release cadence. The DSH appearance plugin belongs to the standalone
  `dsh-glance` project; DS Bot theme and UI adaptation ships in bot-glance's
  `bot-glance-dsh-plugin`.
- Tags are immutable once pushed. Never delete, move or force-push a released
  tag; publish a new patch (or pre-release) version instead.
- `v1.0.0` was the first stable release of the pre-split line (promoted from
  the `0.1.x` development series). The renamed/split `bot-glance` workspace
  starts a fresh `0.1.0` series.

## Changelog

`CHANGELOG.md` uses [Keep a Changelog](https://keepachangelog.com/) format:

- Keep the `## [Unreleased]` section at the top.
- Before tagging, move entries into `## [X.Y.Z] - YYYY-MM-DD` and leave an
  empty `## [Unreleased]` section.
- Stable releases (`X.Y.Z`) require the date; pre-releases may omit it.
- Use the standard `Added`, `Changed`, `Deprecated`, `Removed`, `Fixed`,
  `Security` subsections and link the version at the bottom of the file.
- The GitHub Release body is extracted verbatim from the version section by
  `node ../../../tooling/scripts/release.mjs notes vX.Y.Z`（在项目根目录执行）。

## Release procedure

1. Start from a clean `main` branch whose CI workflow is green.
2. Update `CHANGELOG.md` with an `## [Unreleased]` section or the target
   `## [X.Y.Z]` section.
3. Set and synchronize the version. The monorepo root entry point delegates to
   `tooling/release.py`, which calls the shared `tooling/scripts/release.mjs` for validation and
   syncs `Cargo.toml`, the Alma plugin manifest, all workspace package
   versions in `Cargo.lock`, and the changelog; add `--dry-run` to preview and
   `--no-push` to stop before pushing:

   ```sh
   just release bot-glance X.Y.Z --dry-run
   just release bot-glance X.Y.Z          # commits, tags and pushes unless --no-push
   ```

   The project-local helpers remain available for verification:

   ```sh
   just release-bump X.Y.Z
   just release-check
   just release-check --tag vX.Y.Z
   ```

4. Run the local gates:

   ```sh
   just code-verify
   just test-plugin
   ```

   Packaging changes should also be exercised in the supported environments
   below (at least Ubuntu 26.04 and Fedora 44).
5. If you used the root `just release` entry point instead of the manual
   steps, it already created the `chore(release): bot-glance vX.Y.Z` commit,
   annotated tag and (unless `--no-push`) the push. Otherwise commit the release
   preparation with a Conventional Commit such as
   `chore(release): prepare vX.Y.Z`, then push `main`.
6. For the manual path, tag the release commit and push the tag:

   ```sh
   git tag -a bot-glance-vX.Y.Z -m "bot-glance vX.Y.Z"
   git push origin main bot-glance-vX.Y.Z
   ```

   Pushing and publishing require explicit user authorization; do not push in
   local verification runs.

7. The monorepo's single `.github/workflows/release.yml` routes the
   `bot-glance-v*` tag to this project's release profile. It runs `preflight`,
   calls the registered `bot-glance` gate in `monorepo-ci.yml`, builds both
   package formats and publishes the GitHub Release with assets and
   `SHA256SUMS`.
8. Verify the published release:

   ```sh
   gh run list --workflow release.yml --limit 3
   gh release view bot-glance-vX.Y.Z --json assets --jq '.assets[].name'
   ```

   Download the assets and check `sha256sum -c SHA256SUMS` before announcing
   the release.

For urgent fixes, branch from the faulty release tag, bump the patch version,
add the changelog entry and run the same procedure. Do not rewrite released
tags.

## Release artifacts

Each `bot-glance-v*` tag release publishes:

| Asset | Contents / target |
| --- | --- |
| `bot-glance-<version>.tar.gz` | Source archive of the tagged commit (`git archive`) |
| `bot-glance_<version>_amd64.deb` | Ubuntu 26.04 amd64 package (`bot-glance` zero-GTK daemon + `bot-glance-ui` on-demand GTK 4.20+ UI; `libvpx`, Cairo/Pango, GTK4, `gtk4-layer-shell`, no WebKit; GTK may link GStreamer) |
| `bot-glance-<version>-1.x86_64.rpm` | Fedora 44 x86_64 package (`bot-glance` + `bot-glance-ui`; native Fedora runtime dependencies, no WebKit; GTK may link GStreamer) |
| `bot-glance-<version>-x86_64.AppImage` | Lightweight self-contained x86_64 bundle (bundles `bot-glance`, `bot-glance-ui`, `libvpx`, GTK4 & `gtk4-layer-shell`; no WebKit; GTK media dependencies are retained) |
| `SHA256SUMS` | SHA-256 digest of every asset above |

GitHub also provides its auto-generated source archives, but the explicit
`bot-glance-<version>.tar.gz` asset is the canonical source artifact covered
by `SHA256SUMS`.

Notes:

- All artifacts are currently unsigned. Verify `SHA256SUMS` and the workflow
  run before using them; do not treat unsigned assets as trusted provenance.
- Debian versions map a pre-release hyphen to `~` (for example
  `1.0.0-rc.1` becomes `1.0.0~rc.1`); RPM and AppImage filenames use the
  SemVer spelling. The current release workflow builds only `x86_64`.
- The AppImage bundles both `bot-glance` and `bot-glance-ui` plus non-base
  libraries (`libvpx`, GTK4, `gtk4-layer-shell`, Cairo/Pango). The launcher forwards signals and removes its private loader cache on exit. The bundle includes the GIO TLS module, image loaders, `wl-paste` and `paplay`. It targets glibc 2.43+ (Ubuntu 26.04 baseline) and host-provided
  Wayland/X11/fontconfig libraries.
- The `.deb` is built on Ubuntu 26.04 and requires Ubuntu 26.04 package
  versions. The `.rpm` is built on Fedora 44 and is intended for Fedora 44+.

## CI and automation

The monorepo has one regular CI entry point,
`.github/workflows/monorepo-ci.yml`. A path matrix selects this project,
prepares its `ubuntu-26.04` native dependencies and runs `just ci bot-glance`;
the same workflow is reusable by the central Release entry point.
`.github/workflows/release.yml` is the only release trigger. Its bot-glance
profile validates the SemVer tag, manifest versions and changelog, calls the
project CI gate, builds the Ubuntu `.deb` / `.AppImage` and Fedora `.rpm`, then
creates the source archive, `SHA256SUMS` and GitHub Release. The standalone
`dsh-tui` project has its own lightweight `rust` CI profile and source-only
`dsh-tui-v*` release profile (see [`docs/dsh-tui/RELEASE.md`](../dsh-tui/RELEASE.md)).

The release job has `contents: write` only; all other jobs are read-only.
`tooling/scripts/release.mjs`（跨项目共享，在项目根目录执行；JSON 版本清单读 `scripts/release.json`）提供检查与辅助：

```sh
node ../../../tooling/scripts/release.mjs check [--tag vX.Y.Z]
node ../../../tooling/scripts/release.mjs bump X.Y.Z
node ../../../tooling/scripts/release.mjs notes vX.Y.Z
```

## Supported build environments

The project no longer requires Guix to build. `justfile` auto-detects Guix
(when `GUIX_ENVIRONMENT` is set or a `guix` binary is present) and otherwise
uses the system toolchain directly; set `BOT_GLANCE_NO_GUIX=1` to force the
system toolchain on a Guix machine.

Build requirements (verified in parentheses):

- Rust 1.96+ with `rustfmt` and `clippy` (tested with stable 1.100.x; distro
  Rust packages older than 1.96 cannot satisfy the lockfile).
- `libvpx`, `cairo`, `pango`, `pangocairo`, and `glib-2.0` development files
  for the zero-GTK resident daemon (`bot-glance`).
- GTK 4.20+ and `gtk4-layer-shell` 1.0+ development files for the on-demand
  UI binary (`bot-glance-ui`). The daemon does not use WebKitGTK or GStreamer. The distribution’s GTK package may still require GStreamer.
- `wayland-protocols`, `wayland-scanner`, `libwayland-dev`.
- `pkg-config`, a C compiler and `just`.

Ubuntu 26.04 package names:

```sh
sudo apt-get install -y build-essential pkg-config just \
  libvpx-dev libcairo2-dev libpango1.0-dev libglib2.0-dev \
  libgtk-4-dev libgtk4-layer-shell-dev \
  wayland-protocols libwayland-dev libwayland-bin
curl https://sh.rustup.rs -sSf | sh -s -- -y --profile minimal --default-toolchain stable
source "$HOME/.cargo/env"
```

Fedora 44 package names:

```sh
sudo dnf install -y gcc gcc-c++ pkgconf-pkg-config just \
  libvpx-devel cairo-devel pango-devel glib2-devel \
  gtk4-devel gtk4-layer-shell-devel \
  wayland-devel wayland-protocols-devel
curl https://sh.rustup.rs -sSf | sh -s -- -y --profile minimal --default-toolchain stable
source "$HOME/.cargo/env"
```

Example distrobox validation:

```sh
distrobox create --name dsh-u2604 --image docker.io/library/ubuntu:26.04
distrobox enter dsh-u2604 -- bash -lc '
  sudo apt-get update &&
  sudo apt-get install -y build-essential pkg-config just \
    libvpx-dev libcairo2-dev libpango1.0-dev libglib2.0-dev \
    libgtk-4-dev libgtk4-layer-shell-dev \
    wayland-protocols libwayland-dev libwayland-bin &&
  cargo build --release --locked --workspace
'
```

For packaging, install the runtime helpers and verification tools listed in the bot-glance jobs in the central Release workflow. Debian dependencies come from both binaries via `dpkg-shlibdeps`; Fedora uses RPM automatic ELF dependency discovery. Each build extracts and checks the final artifact with `packaging/verify-package.sh`. To measure a Guix build, pass the actual store output to `bash packaging/measure-guix.sh`. The package closure and the closure of the daemon’s linked libraries are different quantities.

Packaging commands (run on the matching distribution):

```sh
just app-build          # build target/release/bot-glance
just pkg-deb            # Ubuntu 26.04: dist/bot-glance_<version>_amd64.deb
just pkg-rpm            # Fedora 44:   dist/bot-glance-<version>-1.x86_64.rpm
just pkg-appimage       # Ubuntu 26.04: dist/bot-glance-<version>-x86_64.AppImage
```

The Guix package definition (`modules/monorepo/packages/bot-glance.scm` in
the monorepo root) remains a supported reproducible build path (`just
pkg-build`, `just pkg-install`); it reads the version from `Cargo.toml`.

## Related projects

The terminal client is maintained separately as
[`apps/agents/dsh-tui/`](../../apps/agents/dsh-tui/README.md); its release policy
lives in [`docs/dsh-tui/RELEASE.md`](../dsh-tui/RELEASE.md).

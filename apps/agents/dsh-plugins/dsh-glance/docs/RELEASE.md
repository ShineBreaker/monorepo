# Release & Versioning Policy

This document defines how `dsh-glance` is versioned, built, verified and
released. It is the authoritative release policy for maintainers and
automation; `docs/SPEC.md` remains the authority for product behavior.

## Versioning

`dsh-glance` follows [Semantic Versioning 2.0.0](https://semver.org/):

- `MAJOR` increments for incompatible changes to user-visible behavior, CLI
  flags, configuration files or the built-in DSH plugin contract.
- `MINOR` increments for backward-compatible features.
- `PATCH` increments for backward-compatible bug fixes.
- Pre-releases use a SemVer pre-release suffix such as `1.0.0-rc.1`. Build
  metadata (`+...`) is not used for releases and is rejected by the checker.

Rules:

- Git tags are `dsh-glance-v` + the SemVer version (the monorepo prefixes
  every release tag with the project name): `dsh-glance-v1.0.0`,
  `dsh-glance-v1.1.0`, `dsh-glance-v1.0.0-rc.1`. Annotated tags
  (`git tag -a`) are required. Tags up to `dsh-glance-v1.0.0` were carried
  over from the standalone repository.
- `Cargo.toml` `[package].version` is the single source of truth. The
  following files must always carry the same version:
  - `Cargo.toml`
  - `Cargo.lock` (`dsh-glance` package entry)
  - `dsh-glance-plugin/package.json`

  The Guix package definition (`modules/monorepo/packages/dsh-glance.scm` in
  the monorepo root) reads the version from `Cargo.toml`, so it carries no copy.
- The built-in DSH plugin follows the application version; it does not have an
  independent release cadence.
- Tags are immutable once pushed. Never delete, move or force-push a released
  tag; publish a new patch (or pre-release) version instead.
- `v1.0.0` was the first stable release (promoted from the `0.1.x` development
  series).

## Changelog

`CHANGELOG.md` uses [Keep a Changelog](https://keepachangelog.com/) format:

- Keep the `## [Unreleased]` section at the top.
- Before tagging, move entries into `## [X.Y.Z] - YYYY-MM-DD` and leave an
  empty `## [Unreleased]` section.
- Stable releases (`X.Y.Z`) require the date; pre-releases may omit it.
- Use the standard `Added`, `Changed`, `Deprecated`, `Removed`, `Fixed`,
  `Security` subsections and link the version at the bottom of the file.
- The GitHub Release body is extracted verbatim from the version section by
  `node scripts/release.mjs notes vX.Y.Z`.

## Release procedure

1. Start from a clean `main` branch whose CI workflow is green.
2. Update `CHANGELOG.md`.
3. Set and synchronize the version:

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
5. Commit the release preparation with a Conventional Commit such as
   `chore(release): prepare vX.Y.Z`, then push `main`.
6. Tag the release commit and push the tag:

   ```sh
   git tag -a dsh-glance-vX.Y.Z -m "dsh-glance vX.Y.Z"
   git push origin main dsh-glance-vX.Y.Z
   ```

7. The `dsh-glance Release` workflow
   (`.github/workflows/dsh-glance-release.yml` in the monorepo root) runs
   `preflight`, reuses the full `dsh-glance CI` workflow, builds packages and
   publishes the GitHub Release with assets and `SHA256SUMS`.
8. Verify the published release:

   ```sh
   gh run list --workflow dsh-glance-release.yml --limit 3
   gh release view dsh-glance-vX.Y.Z --json assets --jq '.assets[].name'
   ```

   Download the assets and check `sha256sum -c SHA256SUMS` before announcing
   the release.

For urgent fixes, branch from the faulty release tag, bump the patch version,
add the changelog entry and run the same procedure. Do not rewrite released
tags.

## Release artifacts

Each `dsh-glance-v*` tag release publishes:

| Asset | Contents / target |
| --- | --- |
| `dsh-glance-<version>.tar.gz` | Source archive of the tagged commit (`git archive`) |
| `dsh-glance_<version>_amd64.deb` | Ubuntu 26.04 amd64 package (system GTK 4.20+/WebKitGTK 6.0/GStreamer 1.28 runtime libraries) |
| `dsh-glance-<version>-1.x86_64.rpm` | Fedora 44 x86_64 package (native Fedora runtime dependencies) |
| `dsh-glance-<version>-x86_64.AppImage` | Self-contained x86_64 bundle (bundled GTK/WebKit/GStreamer/WebKit helpers) |
| `SHA256SUMS` | SHA-256 digest of every asset above |

GitHub also provides its auto-generated source archives, but the explicit
`dsh-glance-<version>.tar.gz` asset is the canonical source artifact covered
by `SHA256SUMS`.

Notes:

- All artifacts are currently unsigned. Verify `SHA256SUMS` and the workflow
  run before using them; do not treat unsigned assets as trusted provenance.
- Debian versions map a pre-release hyphen to `~` (for example
  `1.0.0-rc.1` becomes `1.0.0~rc.1`); RPM and AppImage filenames use the
  SemVer spelling. The current release workflow builds only `x86_64`.
- The AppImage bundles non-base libraries and WebKit helper processes. Its
  `AppRun` uses the bundled `bwrap` to overlay its `/usr` read-only inside a
  private namespace (the host filesystem is not modified). It requires
  unprivileged user namespaces (also required by WebKit's own sandbox),
  glibc 2.43 or newer (the Ubuntu 26.04 build baseline), and host-provided
  graphics/DRM/X11/Wayland/fontconfig libraries; it targets modern Wayland
  desktops (Ubuntu 26.04+, Fedora 44+ or newer equivalent stacks).
- The `.deb` is built on Ubuntu 26.04 and requires Ubuntu 26.04 package
  versions. The `.rpm` is built on Fedora 44 and is intended for Fedora 44+.

## CI and automation

Two GitHub Actions workflows in the monorepo root implement the policy:

- `.github/workflows/dsh-glance-ci.yml` runs on `main` pushes and pull
  requests that touch `apps/agents/dsh-plugins/dsh-glance/`: installs system
  dependencies directly on `ubuntu-26.04` (no Guix required),
  then runs `just code-verify`, `just test-plugin` and
  `node scripts/release.mjs check`. It is reusable via `workflow_call`.
- `.github/workflows/dsh-glance-release.yml` triggers on `dsh-glance-v*` tag pushes:
  1. `preflight`: validates the SemVer tag, manifest versions and changelog
     section.
  2. `verify`: calls the CI workflow.
  3. `package-linux`: builds the Ubuntu 26.04 binary once, then `.deb` and
     `.AppImage`.
  4. `package-rpm`: builds the binary and `.rpm` inside a Fedora 44 container.
  5. `publish`: downloads artifacts, creates the source archive and
     `SHA256SUMS`, and creates the GitHub Release with `GITHUB_TOKEN`.

The release job has `contents: write` only; all other jobs are read-only.
`scripts/release.mjs` is the only version-sync/check implementation:

```sh
node scripts/release.mjs check [--tag vX.Y.Z]
node scripts/release.mjs bump X.Y.Z
node scripts/release.mjs notes vX.Y.Z
```

## Supported build environments

The project no longer requires Guix to build. `justfile` auto-detects Guix
(when `GUIX_ENVIRONMENT` is set or a `guix` binary is present) and otherwise
uses the system toolchain directly; set `DSH_GLANCE_NO_GUIX=1` to force the
system toolchain on a Guix machine.

Build requirements (verified in parentheses):

- Rust 1.96+ with `rustfmt` and `clippy` (tested with stable 1.100.x; distro
  Rust packages older than 1.96 cannot satisfy the lockfile).
- GTK 4.20+ (tested 4.20.4, 4.22.4, 4.22.5) with the `v4_20` API used by the
  companion transform.
- WebKitGTK 6.0 2.40+ (tested 2.50+, 2.52.6, 2.54.x).
- gtk4-layer-shell 1.0+ (tested 1.3.0).
- GStreamer with `gstreamer-1.0`, `gstreamer-app-1.0`, `gstreamer-video-1.0`
  development files and `gstreamer1.0-plugins-base/good/bad` runtime plugins
  (`codecalpha` provides `vp9alphadecodebin`; tested 1.26.11 and 1.28.x).
- `wayland-protocols` containing `staging/ext-background-effect/ext-background-effect-v1.xml`
  for the GTK &lt; 4.24 blur fallback, `wayland-scanner`, `libwayland-dev`.
- `pkg-config`, a C compiler and `just`.

Verified build environments (x86_64, built in distrobox containers; Ubuntu
26.04 and Fedora 44 packages were also installed into clean containers for
smoke checks):

| Environment | GTK | WebKitGTK | GStreamer | glibc |
| --- | --- | --- | --- | --- |
| Ubuntu 26.04 | 4.22.4 | 2.52.6 | 1.28.2 | 2.43 |
| Fedora 44 | 4.22.5 | 2.54.3 | 1.28.10 | 2.43 |
| Fedora 43 | 4.20.4 | 2.54.2 | 1.26.11 | 2.42 |

Ubuntu 26.04 package names:

```sh
sudo apt-get install -y build-essential pkg-config just \
  libgtk-4-dev libwebkitgtk-6.0-dev libgtk4-layer-shell-dev \
  libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
  wayland-protocols libwayland-dev libwayland-bin
curl https://sh.rustup.rs -sSf | sh -s -- -y --profile minimal --default-toolchain stable
source "$HOME/.cargo/env"
```

Fedora 44 package names:

```sh
sudo dnf install -y gcc gcc-c++ pkgconf-pkg-config just \
  gtk4-devel webkitgtk6.0-devel gtk4-layer-shell-devel \
  gstreamer1-devel gstreamer1-plugins-base-devel \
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
    libgtk-4-dev libwebkitgtk-6.0-dev libgtk4-layer-shell-dev \
    libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
    wayland-protocols libwayland-dev libwayland-bin &&
  cargo build --release --locked
'
```

Packaging commands (run on the matching distribution):

```sh
just app-build          # build target/release/dsh-glance
just pkg-deb            # Ubuntu 26.04: dist/dsh-glance_<version>_amd64.deb
just pkg-rpm            # Fedora 44:   dist/dsh-glance-<version>-1.x86_64.rpm
just pkg-appimage       # Ubuntu 26.04: dist/dsh-glance-<version>-x86_64.AppImage
```

The Guix package definition (`modules/monorepo/packages/dsh-glance.scm` in
the monorepo root) remains a supported reproducible build path (`just
pkg-build`, `just pkg-install`); it reads the version from `Cargo.toml`.

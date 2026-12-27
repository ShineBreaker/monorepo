# dsh-tui

`dsh-tui` is a self-contained terminal client for a local DeepSeek Harness (`dsh web`) workspace and the DS-Bot local API. It has no GTK, WebKit, GStreamer, Wayland or desktop-pet dependency.

UI/UX guidance follows the repository [global design guidelines](../../../docs/DESIGN.md); they take precedence over project-specific rules.

## Collaboration conventions

- Read this file and [`docs/dsh-tui/SPEC.md`](../../../docs/dsh-tui/SPEC.md) (at the monorepo root) before changing the project. The specification is the sole engineering authority; follow its architecture, acceptance gates, and commit messages without skipping stages.
- `dsh-tui` was extracted from `dsh-glance` as an independent top-level project and owns its namespace: config directory `${XDG_CONFIG_HOME:-~/.config}/dsh-tui`, environment variables `DSH_TUI_*`, OSC 7501 `app=dsh-tui`, and release tag prefix `dsh-tui-v`. It never depends on `bot-glance`/`dsh-glance`; it may read saved DSH credentials from `${XDG_CONFIG_HOME:-~/.config}/bot-glance` as a read-only fallback and never writes there.
- Use direnv for the development environment, with the GUI-free `manifest.scm` as its Guix environment source. Run compilation, checks, tests, and the application through the recipes in `justfile` (`just ci` is the local gate). Never add GTK/WebKit/GStreamer/Wayland packages to this project.
- Do not commit `references/`, `target/`, local configuration, credentials, tokens, or `launch-url`/`session` files.
- All user-facing strings go through `src/i18n/locales/{zh-CN,en}/{core,tui}.json` and `src/i18n`; run `node scripts/check-i18n.mjs` after touching copy or UI code.
- On this host, the `dsh web` service (port 3080) is managed by the Guix Shepherd user service `dsh-web`; restart it with `herd restart dsh-web` (check with `herd status dsh-web`, log at `~/.local/state/dsh/web.log`). Do not kill or restart it with ad-hoc process commands.
- Shared skills live at the repository root `.agents/skills/`, never inside this project.

## Documentation

- [`docs/dsh-tui/SPEC.md`](../../../docs/dsh-tui/SPEC.md) — authoritative project specification and acceptance gates.
- [`docs/dsh-tui/GUIDE.md`](../../../docs/dsh-tui/GUIDE.md) — user guide, keys, OSC 7501 and exit codes.
- [`docs/dsh-tui/DEVELOPMENT.md`](../../../docs/dsh-tui/DEVELOPMENT.md) — architecture, commands and quality gates.
- [`docs/dsh-tui/RELEASE.md`](../../../docs/dsh-tui/RELEASE.md) — versioning and release policy.

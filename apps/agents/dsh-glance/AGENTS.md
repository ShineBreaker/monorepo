# dsh-glance

`dsh-glance` is a lightweight native GTK companion and on-demand WebKit shell for a local DeepSeek Harness web service.

UI/UX design follows the repository [global design guidelines](../../../docs/DESIGN.md); they take precedence over project-specific design rules.

## Collaboration conventions

- Read this file and `docs/dsh-glance/SPEC.md` (at the monorepo root) before changing the project. The specification is the sole engineering authority; follow its milestone order, acceptance gates, architecture, and commit messages without skipping stages.
- The legacy read-only prototype under `~/.config/Cindy/owners/bc4f4e92f16c2954d009/bots/cindy-default/workspace/dsh-shell-proto/` no longer exists in the current environment; do not recreate or depend on it.
- Use direnv for the development environment, with `manifest.scm` as its Guix environment source. Run compilation, checks, tests, and the application through the recipes in `justfile`.
- Do not commit `references/`, `target/`, local configuration, credentials, tokens, or `web.json`.
- Before implementing DSH client behavior, inspect the real DSH client source from the installed `deepseek-harness-bin` (`@deepseek-ai/*` packages; a snapshot may live in the ignored `references/dsh/`), and record verified API details in the ignored `references/DSH_API_NOTES.md`.
- On this host, the `dsh web` service (port 3080) is managed by the Guix Shepherd user service `dsh-web`; restart it with `herd restart dsh-web` (check with `herd status dsh-web`, log at `~/.local/state/dsh/web.log`). Do not kill or restart it with ad-hoc process commands.

## Documentation and skills

- `docs/dsh-glance/SPEC.md` — authoritative project specification and staged acceptance criteria; the other project docs live under `docs/dsh-glance/`.
- Repository-root `.agents/skills/debug-main-window/` — main-window debugging handbook and gdb probe. Skills are shared and live at the repository root, never inside a project.

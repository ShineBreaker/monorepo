# dsh-glance

`dsh-glance` is a lightweight native GTK companion and on-demand WebKit shell for a local DeepSeek Harness web service.

## Collaboration conventions

- Read this file and `docs/SPEC.md` before changing the project. The specification is the sole engineering authority; follow its milestone order, acceptance gates, architecture, and commit messages without skipping stages.
- Keep changes focused and consistent with the existing style. Do not modify the read-only prototype under `~/.config/Cindy/owners/bc4f4e92f16c2954d009/bots/cindy-default/workspace/dsh-shell-proto/`.
- Use direnv for the development environment, with `manifest.scm` as its Guix environment source. Run compilation, checks, tests, and the application through the recipes in `justfile`.
- Do not commit `references/`, `target/`, local configuration, credentials, tokens, or `web.json`.
- Before implementing DSH client behavior, inspect the real source in `references/dsh/` and record verified API details in the ignored `references/DSH_API_NOTES.md`.

## Documentation and skills

- `docs/SPEC.md` — authoritative project specification and staged acceptance criteria.
- Repository-root `.agents/skills/debug-main-window/` — main-window debugging handbook and gdb probe. Skills are shared and live at the repository root, never inside a project.

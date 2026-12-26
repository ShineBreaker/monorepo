<div align="center">

# dsh-tui

**A self-contained terminal client for [DeepSeek Harness](https://github.com/deepseek-ai) Workspace and the DS-Bot local API.**

One binary, two modes, zero GTK / WebKit / GStreamer dependencies.

<p>
  <a href="README.md"><strong>English</strong></a> ·
  <a href="README.zh-CN.md">简体中文</a>
</p>

</div>

---

`dsh-tui` is the standalone extraction of the terminal interface formerly shipped as `dsh-glance --tui`. It runs in any interactive terminal, needs no `DISPLAY` or `WAYLAND_DISPLAY`, and can run alongside a desktop client or alone.

## Modes

- **Workspace mode (default)** — connects to a local `dsh web` over its RPC and `/api/remote.mux` event stream. It opens an opencode-style conversation home for the current directory (or `DIR`), supports native sessions, models, workspace grouping, approvals/questions, mouse input and OSC 7501 status.
- **Bot mode** — talks to the DS-Bot local HTTP/SSE API: bot list and health, long-lived history, streaming runs, cancel/resume, approvals and questions. Switch with `Ctrl+T` or the clickable `Chat / Bot` toggle.

## Usage

```sh
dsh-tui                 # Workspace mode for the current directory
dsh-tui ~/Projects/demo # Workspace mode for DIR
dsh-tui --help          # Help
dsh-tui --version       # Version
```

`stdin` and `stdout` must both be a TTY. The process exits with:

| Code | Meaning |
| :--- | :--- |
| `0` | `Ctrl+Q` in the normal idle state with no modal/Help/active run |
| `1` | Non-TTY input/output, terminal init/render failure, or quitting from the startup configuration error screen (`Ctrl+Q`) |
| `2` | CLI usage error (unknown option, extra arguments, invalid or missing directory) |
| `130` | `Ctrl+C` (or SIGINT) |
| `143` | SIGTERM |

## Configuration & credentials

`dsh-tui` is read-only: it never creates or rewrites `config.toml`, `launch-url`, or `session`.

- Config: `${XDG_CONFIG_HOME:-~/.config}/dsh-tui/config.toml` — only `[dsh]` (`url`, `home`, `retry_*`), DS-Bot fields in `[pet]` (`ds_bot_enabled`, `ds_bot_id`, `ds_bot_endpoint`, `ds_bot_token`), and `[ui].language` are read. Missing files fall back to `DSH_URL`, `DSH_HOME`, `DS_BOT_API_ENDPOINT`, `DS_BOT_API_TOKEN`, candidate DSH homes, and system locale.
- DSH credentials: `dsh-tui` reads `launch-url` and `session` from `${XDG_CONFIG_HOME:-~/.config}/dsh-tui/`; when absent it performs a **read-only** lookup in `${XDG_CONFIG_HOME:-~/.config}/bot-glance/`. A newly exchanged cookie from the launch URL is kept in memory only.
- Environment: `DSH_TUI_LANG` (`zh-CN`, `en`, `auto`), `DSH_TUI_THEME` (`dark`, `light`), `DSH_TUI_PROGRAM_STATUS` (set `0`/`false` to disable OSC 7501), `DS_BOT_API_ENDPOINT`, `DS_BOT_API_TOKEN`, `DSH_URL`, `DSH_HOME`, `NO_COLOR`.

## Build & test

Requires Rust 1.96+ (or GNU Guix with the lightweight `manifest.scm`).

```sh
just build          # Release binary at target/release/dsh-tui
just run            # Build debug and start dsh-tui
just test           # Offline Rust tests
just ci             # fmt-check + i18n guard + clippy + tests + check + release check
just release-check  # Validate Cargo.toml / Cargo.lock / CHANGELOG.md
```

The dependency tree contains no GTK, WebKit, GStreamer, or Wayland crates (`cargo tree | grep -iE 'gtk|webkit|gstreamer|wayland'` is empty).

## Documentation

- [Specification](../../../docs/dsh-tui/SPEC.md)
- [User guide](../../../docs/dsh-tui/GUIDE.md)
- [Development guide](../../../docs/dsh-tui/DEVELOPMENT.md)
- [Release policy](../../../docs/dsh-tui/RELEASE.md)
- [Changelog](CHANGELOG.md)

## License

- **Code**: Licensed under [MITNC-1.0](LICENSE) (`LicenseRef-MITNC-1.0`, MIT + NO CLAUDE License).
- **Subcomponents**: This project currently bundles no third-party source code under a separate license; its Markdown renderer (`tui-markdown`) is a crates.io dependency consumed under its own upstream license and does not include a vendored Mermaid renderer. Mermaid code fences are rendered as syntax-highlighted code. Dependencies' licenses are recorded in `Cargo.lock` and their package metadata.

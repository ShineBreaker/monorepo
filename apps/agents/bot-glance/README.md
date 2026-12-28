<div align="center">

<img src="assets/bot-glance.svg" alt="BOT Glance icon" width="128" height="128" />

# BOT Glance

**A featherweight native Wayland companion & multi-backend workspace for [DeepSeek Harness](https://github.com/deepseek-ai) and Alma.**

Always one click away on your desktop. A native settings center manages backends, pets and interaction; the DSH WebKit workspace now lives in the standalone `dsh-glance` package and is opened through `dsh://` deep links.

<p>
  <a href="README.md"><strong>English</strong></a> ·
  <a href="README.zh-CN.md">简体中文</a>
</p>

![Rust & GTK4](https://img.shields.io/badge/GTK4-Rust-orange?style=flat-square&logo=rust)
![Wayland Layer-Shell](https://img.shields.io/badge/Wayland-Layer--Shell-blue?style=flat-square)
![Built with Guix](https://img.shields.io/badge/Built%20with-GNU%20Guix-yellow?style=flat-square)
![Bilingual UI](https://img.shields.io/badge/UI-English%20%7C%20%E7%AE%80%E4%BD%93%E4%B8%AD%E6%96%87-teal?style=flat-square)
![License: MITNC-1.0](https://img.shields.io/badge/License-MITNC--1.0-red?style=flat-square)

</div>

---

## Why BOT Glance?

Keeping a full browser window open all day just to check on your local `dsh web` or Alma agents burns hundreds of megabytes of RAM and clutters your tiling workspace.

**BOT Glance flips the model:**

- **20–40 MB always-on presence** — Lives on your desktop as a minimal translucent badge (or an animated native desktop pet) with zero WebKit overhead.
- **Multi-backend Quick Prompt from anywhere** — The Quick Prompt target chip follows the most recently active Bot or pins a specific Alma / DSH Bot. Click your companion or hit a global shortcut to send a prompt—or drop files straight onto it—without opening the main window.
- **Pluggable DSH frontend via `dsh://`** — The DSH WebKit6 workspace moved to `dsh-glance` (`apps/agents/dsh-glance/`). Bot-glance generates upstream-compatible `dsh://open` / plugin-extended `dsh://session/<id>` links and launches `[dsh].frontend` (currently only `dsh-glance`). Bot-glance itself has no WebKit dependency.

---

## Highlights

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>🪶 Featherweight Companion</h3>
      <p>
        Built natively with <strong>GTK4 + gtk4-layer-shell</strong>. Shows live connection and session state at a glance (idle, working, needs input, error, done) and pops up compact native toasts when an agent needs you—click any toast to jump straight to that session.
      </p>
    </td>
    <td width="50%" valign="top">
      <h3>🐾 Native Desktop Pet</h3>
      <p>
        Have <a href="https://github.com/PC2005-cloud/dsh-pet">dsh-pet</a> artwork? Your floating badge automatically transforms into a <strong>GStreamer VP9-alpha</strong> native desktop pet with physics-based drag &amp; throw, sleep mode, click reactions, multi-pet support, and live work-status speech bubbles.
      </p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>⚡ Quick Prompt, Multi-Bot Chip &amp; Big Bang</h3>
      <p>
        Short-click the badge/pet (or bind <code>bot-glance --toggle-prompt</code>) for an instant native prompt bar with a Bot target chip (follow the most recently active Bot or pin an Alma / DSH Bot) and <strong>One Step</strong> contextual quick actions. Drop files, URLs, images, or text straight onto the companion, or trigger <strong>Big Bang</strong> (<code>bot-glance --big-bang</code> or middle-click) to split text into word/sentence chips and dispatch them.
      </p>
    </td>
    <td width="50%" valign="top">
      <h3>🪟 Conditionally Available Frosted-Glass Main Window</h3>
      <p>
        Opens the configured DSH frontend (`dsh-glance`) with <code>dsh://open</code> / <code>dsh://session/&lt;id&gt;</code> when the DSH backend is enabled; otherwise opens the backend settings page. WebKit and DSH appearance plugins live in the separate <code>dsh-glance</code> project.
      </p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>🎛️ Native GTK4 Settings Center &amp; Bundled Plugins</h3>
      <p>
        <code>bot-glance --open-settings</code> opens a six-page native settings center in a grouped sidebar with icon cards: <strong>Backends &amp; Plugins</strong> (DSH / Alma detection, hot switches, endpoints, plugin repair), <strong>Appearance</strong> (large pet preview, form cards, thumbnails, badge appearance and native Rust asset download), <strong>Quota &amp; alerts</strong> (Magpie / AI UsageBar target, alert scope, thresholds and a visual quota overview), <strong>Lines</strong> (JSON line pack and template guide), <strong>Assistant &amp; Interaction</strong>, and <strong>General &amp; about</strong> (language, DSH frontend selection/startup, config and log paths). Bundled plugin: the zero-dependency Alma bridge plugin (<code>pet_notify</code> / <code>pet_express</code>); DSH appearance plugins moved to <code>dsh-glance</code>.
      </p>
    </td>
    <td width="50%" valign="top">
      <h3>🔔 System Tray &amp; Bilingual UI</h3>
      <p>
        Registers a native <code>StatusNotifierItem</code> tray icon with Settings, Quick prompt, Reconnect and Quit items; <em>Open DSH frontend</em> is shown when the DSH backend is enabled and the configured frontend is supported. Ships with <strong>English</strong> and <strong>简体中文</strong> interfaces (or follow the system locale, applied on restart); <code>ui.language</code> defaults to <code>zh-CN</code>.
      </p>
    </td>
  </tr>

---

## Quick Start

### 1. Install or Build

Prebuilt release assets (`.deb`, `.rpm`, `.AppImage`) and source archives are published on [GitHub Releases](https://github.com/ShineBreaker/monorepo/releases). Verify `sha256sum -c SHA256SUMS` before installing; target systems and package details are in [Release & Versioning](../../../docs/bot-glance/RELEASE.md).

Or build from source with [GNU Guix](https://guix.gnu.org/) (or a modern Linux distribution toolchain; see [Development & Verification](../../../docs/bot-glance/DEVELOPMENT.md)):

```sh
just pkg-install        # Build & install into your active Guix profile (~/.guix-profile)
# Or build locally:
just app-build          # Compiles release binary to target/release/bot-glance
```

### 2. Launch & Start Using

Run `bot-glance` (or launch it from your app menu):

```sh
bot-glance
```

The companion starts as a floating badge or native desktop pet without opening the DSH frontend (<code>dsh.open_on_startup</code> defaults to <code>false</code>). Configure what you need:

1. Run `bot-glance --open-settings` to open the **native settings center**: enable DSH or Alma on **Backends &amp; Plugins** (probe and hot switch; plugin lifecycle operations are adapter-owned), manage the pet and download assets (`dsh-pet` v0.4.14, native Rust download) on **Pet &amp; Appearance**, configure Quick Prompt on **Assistant &amp; Interaction**, and pick language (English / 简体中文 / follow system) plus DSH frontend selection and startup toggle on **General**.
2. Run `bot-glance --open-main` to launch the configured DSH frontend via `dsh://open`. First-time DSH plugin onboarding (appearance plugin, DS Bot adapter, launch-url sync) lives in `dsh-glance`.
3. With the DSH backend disabled or an unsupported frontend, `--open-main` / `--open-session` open the backend page of the settings center instead.

### 3. Add a Wayland Keybinding (Optional, niri example)

```kdl
binds {
    Mod+Shift+P { spawn "bot-glance" "--toggle-prompt"; }
    Mod+Shift+G { spawn "bot-glance" "--open-main"; }
}
```

---

## Essential Commands

```sh
bot-glance                      # Start background daemon & desktop companion
bot-glance --open-settings      # Open the native settings center (Backends / Appearance / Quota / Lines / Assistant / General)
bot-glance --open-main          # Open dsh://open via the configured DSH frontend (falls back to backend settings when unavailable)
bot-glance --open-session <ID>  # Open dsh://session/<ID> in the configured DSH frontend
bot-glance --toggle-prompt      # Toggle the Quick Prompt panel
bot-glance --big-bang           # Open Big Bang word/sentence splitter from clipboard
bot-glance --status             # Print connection, window, and companion status
bot-glance --quit               # Quit gracefully
```

---

## Documentation

Technical details, configuration keys, and developer workflows live in focused guides:

| Document | What's Inside |
| :--- | :--- |
| [User Guide](../../../docs/bot-glance/GUIDE.md) | Installation, setup flow, DSH login flow, multi-backend settings, controls, CLI flags, Wayland/niri rules, and known limitations |
| [Configuration & Plugin](../../../docs/bot-glance/CONFIGURATION.md) | Current `config.toml` reference (including `[backends]`), hot-reload vs restart rules, language resolution, and plugin ownership boundaries |
| [Native Desktop Pet](../../../docs/bot-glance/DESKTOP_PET.md) | Asset discovery, pet packs, GStreamer playback, Wayland input shaping, physics, and resource footprint |
| [Pet lines file](../../../docs/bot-glance/PET_LINES.md) | Writing your own lines JSON: scenes, variables, random pools, silence/override rules, limits, and troubleshooting |
| [Development & Verification](../../../docs/bot-glance/DEVELOPMENT.md) | Guix dev shell, `justfile` recipes, static gates, i18n checks, and live Wayland testing |
| [Architecture Map](../../../docs/bot-glance/engineering/ARCHITECTURE.md) | Runtime topology, multi-backend state ownership, and module boundaries |

The terminal interface lives in the standalone top-level project [`dsh-tui`](../dsh-tui/README.md) (`apps/agents/dsh-tui/`).

---

## License & Attribution

- **Code**: Licensed under the [MITNC-1.0](LICENSE) license.
- **Desktop Pet Artwork**: Runtime-compatible with [dsh-pet](https://github.com/PC2005-cloud/dsh-pet) v0.4.14 (code licensed under MIT; assets treated as **CC BY-NC-SA 4.0** — attribution, non-commercial, share-alike). `bot-glance` does **not** bundle or distribute any pet assets; it only reads assets already present on your machine or downloaded on demand to your local data directory.

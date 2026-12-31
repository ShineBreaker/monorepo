<div align="center">

<img src="assets/bot-glance.svg" alt="BOT Glance icon" width="128" height="128" />

# BOT Glance

**A featherweight dual-process native Wayland companion & multi-backend workspace for [DeepSeek Harness](https://github.com/deepseek-ai) and Alma.**

Always one click away on your desktop with a zero-GTK native Wayland daemon (`bot-glance`) and an on-demand GTK4 UI (`bot-glance-ui`) that exits after five idle seconds; the DSH workspace opens in DeepSeek Harness Desktop by default.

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

- **Dual-process, zero-GTK resident footprint** — The resident `bot-glance` daemon uses pure `wayland-client` + `wl_shm` + Cairo/Pango + single-threaded `libvpx` VP9-alpha (no GTK4, no GStreamer, no WebKit, no Jieba, no Zstd). Complex windows live in `bot-glance-ui`, which exits five seconds after the last window closes and pending submissions or downloads finish. The daemon stays alive. GTK may still bring in graphics and media libraries through the UI package.
- **Multi-backend Quick Prompt from anywhere** — The Quick Prompt target chip follows the most recently active Bot or pins a specific Alma / DSH Bot. Click your companion or hit a global shortcut to send a prompt—or drop files straight onto it—without opening the main window.
- **Pluggable DSH frontend via `dsh://`** — Choose DeepSeek Harness Desktop (default) or `dsh-glance` in **Settings → Connection**. The official app opens its main window. Select `dsh-glance` for direct session links. Neither frontend is bundled.
- **Bundled DSH plugin profile** — **Connections → Advanced** selects the DSH profile where the bundled plugin is detected, installed, updated and removed. It defaults to `desktop` for DeepSeek Harness Desktop; choose `web` for a `dsh web` profile.

---

## Highlights

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>🪶 Zero-GTK Native Wayland Companion</h3>
      <p>
        The resident <code>bot-glance</code> daemon renders compact <code>wl_shm</code> + Cairo/Pango Layer-Shell surfaces directly over <code>wayland-client</code> (zero GTK4/GL/Vulkan threads). Shows live connection and session state at a glance (idle, working, needs input, error, done) and spawns on-demand toasts when an agent needs you—click any toast to jump straight to that session.
      </p>
    </td>
    <td width="50%" valign="top">
      <h3>🐾 Native Desktop Pet (<code>libvpx</code>)</h3>
      <p>
        Have <a href="https://github.com/PC2005-cloud/dsh-pet">dsh-pet</a> artwork? Your floating badge automatically upgrades to a compact <strong>pure-Rust WebM + single-threaded <code>libvpx</code> VP9-alpha</strong> native desktop pet with physics-based drag &amp; throw, sleep mode, click reactions, multi-pet support, and on-demand speech bubbles.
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
        Opens the selected frontend when the DSH backend is enabled; otherwise opens the backend settings page. WebKit and DSH appearance plugins live in the separate <code>dsh-glance</code> project.
      </p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>🎛️ On-Demand 5-Page Settings Center &amp; Bundled Plugins</h3>
      <p>
        <code>bot-glance --open-settings</code> spawns <code>bot-glance-ui</code> (which exits after 5 s of inactivity) with a crisp 5-page flat sidebar: <strong>Connections</strong> (Alma / DSH detection, hot switches, online bot chips, endpoints, DSH session defaults, plugin management), <strong>Appearance</strong> (visual companion mode cards, thumbnail pet gallery, live badge preview stage, plus embedded Petdex Community &amp; Portrait Editor subviews), <strong>Interaction &amp; lines</strong> (hold-to-drag &amp; toast sliders, position reset, clickable speech-bubble lines preview), <strong>Quotas</strong> (live Cairo quota meter with threshold tick marks, interactive threshold chips, direct-click target list &amp; alert switches), and <strong>General</strong> (instant live language switch, DSH frontend cards, quick open/copy paths &amp; diagnostics). Bundled plugins share the unified <code>bot-glance.sock</code> driver protocol.
      </p>
    </td>
    <td width="50%" valign="top">
      <h3>🔔 System Tray &amp; Bilingual UI</h3>
      <p>
        Registers a native <code>StatusNotifierItem</code> tray icon with Quick prompt, Big Bang, Reset companion position, Settings, Reload configuration, Reconnect and Quit; <em>Open DSH frontend</em> is shown when the DSH backend is enabled and the configured frontend is supported. Ships with <strong>English</strong> and <strong>简体中文</strong> interfaces (or follow the system locale, applied live); <code>ui.language</code> defaults to <code>zh-CN</code>.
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

1. Run `bot-glance --open-settings` to open the **on-demand 5-page Settings Center**: enable Alma or DSH and configure DSH session defaults on **Connections**, pick your companion form, browse pets, preview the badge or open embedded Petdex / Portrait subviews on **Appearance**, tune interaction sliders and preview custom lines on **Interaction & lines**, configure live visual quota meters and threshold chips on **Quotas**, and switch language live or choose the DSH frontend on **General**.
2. Run `bot-glance --open-main` to launch the configured DSH frontend via `dsh://open`. Install the official `deepseek-harness` executable on your PATH. Existing configurations that select `dsh-glance` keep that choice until changed.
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
bot-glance --open-settings      # Open the 5-page Settings Center (Connections / Appearance / Interaction / Quotas / General)
bot-glance --open-main          # Open dsh://open via the configured DSH frontend (falls back to backend settings when unavailable)
bot-glance --open-session <ID>  # Open Desktop’s main window or jump to <ID> in dsh-glance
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
| [Native Desktop Pet](../../../docs/bot-glance/DESKTOP_PET.md) | Asset discovery, pet packs, single-threaded `libvpx` VP9-alpha playback, Wayland input shaping, physics, and resource footprint |
| [Pet lines file](../../../docs/bot-glance/PET_LINES.md) | Writing your own lines JSON: scenes, variables, random pools, silence/override rules, limits, and troubleshooting |
| [Development & Verification](../../../docs/bot-glance/DEVELOPMENT.md) | Guix dev shell, `justfile` recipes, static gates, i18n checks, and live Wayland testing |
| [Architecture Map](../../../docs/bot-glance/engineering/ARCHITECTURE.md) | Runtime topology, multi-backend state ownership, and module boundaries |

The terminal interface lives in the standalone top-level project [`dsh-tui`](../dsh-tui/README.md) (`apps/agents/dsh-tui/`).

---

## License & Attribution

- **Code**: Licensed under the [MITNC-1.0](LICENSE) license.
- **Desktop Pet Artwork**: Runtime-compatible with [dsh-pet](https://github.com/PC2005-cloud/dsh-pet) v0.4.14 (code licensed under MIT; assets treated as **CC BY-NC-SA 4.0** — attribution, non-commercial, share-alike). `bot-glance` does **not** bundle or distribute any pet assets; it only reads assets already present on your machine or downloaded on demand to your local data directory.

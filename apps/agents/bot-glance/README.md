<div align="center">

<img src="assets/bot-glance.svg" alt="bot-glance icon" width="128" height="128" />

# bot-glance

**A featherweight native Wayland companion & on-demand frosted-glass workspace for [DeepSeek Harness](https://github.com/deepseek-ai).**

Always one click away on your desktop. Zero browser bloat when idle.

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

## Why `bot-glance`?

Keeping a full browser window open all day just to check on your local `dsh web` agent burns hundreds of megabytes of RAM and clutters your tiling workspace.

**`bot-glance` flips the model:**

- **20–40 MB always-on presence** — Lives on your desktop as a minimal translucent badge (or an animated native desktop pet) with zero WebKit overhead.
- **Instant Quick Prompt from anywhere** — Click your companion or hit a global shortcut to fire off a prompt—or drop files straight onto it—without ever opening the main window.
- **Full DSH WebUI on demand, auto-freed when idle** — Opens a frosted-glass WebKit6 window whenever you need the full workspace, hides it on close, and automatically tears down WebKit processes after 10 minutes of idle time.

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
      <h3>⚡ Quick Prompt, One Step &amp; Big Bang</h3>
      <p>
        Short-click the badge/pet (or bind <code>bot-glance --toggle-prompt</code>) for an instant native prompt bar with <strong>One Step</strong> contextual quick actions. Drop files, URLs, images, or text straight onto the companion, or trigger <strong>Big Bang</strong> (<code>bot-glance --big-bang</code> or middle-click) to split text into word/sentence chips, click or press-and-drag sweep across ranges, and dispatch directly to DSH.
      </p>
    </td>
    <td width="50%" valign="top">
      <h3>🪟 Frosted-Glass Main Window</h3>
      <p>
        Lazy-loaded <strong>WebKit6</strong> window with native Wayland background blur, light/dark theme synchronization, and translucent DSH shell styling. Closing hides it in the background; idle auto-destroy reclaims WebKit memory automatically.
      </p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>🧩 Native DSH Settings Integration</h3>
      <p>
        Includes zero-dependency <strong>DSH plugins</strong>: the main plugin adds a <em>Desktop Companion</em> page right inside DSH Settings—complete with a live blur preview, pet picker, 1-click asset downloader, hot-reload config, and automatic login sync on DSH 0.3.0+—while the bundled DS Bot adapter plugin keeps the current page visible behind DS Bot's settings search and lets its full settings sheet fill the window.
      </p>
    </td>
    <td width="50%" valign="top">
      <h3>🔔 System Tray &amp; Bilingual UI</h3>
      <p>
        Registers a native <code>StatusNotifierItem</code> tray icon for quick access, and ships with polished <strong>English</strong> and <strong>简体中文</strong> interfaces across both the native app and DSH settings UI.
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

### 2. Launch & Guided Setup

Run `bot-glance` (or launch it from your app menu):

```sh
bot-glance
```

On first launch, a **5-step setup wizard** walks you through everything automatically:
1. Installs the bundled **bot-glance settings plugin** and **bot-glance DS Bot adapter plugin** into your DSH `web` profile (with automatic login sync on DSH 0.3.0+), and recommends the DSH 0.4-compatible DS Bot `0.4.16-alpha.11` build.
2. Optionally downloads **desktop pet assets** (`dsh-pet` v0.4.14) directly—no duplicate web-page pet needed.
3. Connects to `dsh web` (automatically via the plugin, or by pasting the startup line once).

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
bot-glance --open-main          # Open or focus the main workspace window
bot-glance --open-session <ID>  # Open main window directly to a session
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
| [User Guide](../../../docs/bot-glance/GUIDE.md) | Installation, onboarding, DSH login flow, controls, CLI flags, Wayland/niri rules, and known limitations |
| [Configuration & Plugin](../../../docs/bot-glance/CONFIGURATION.md) | Full `config.toml` reference, hot-reload vs restart rules, language resolution, and DSH plugin endpoints |
| [Native Desktop Pet](../../../docs/bot-glance/DESKTOP_PET.md) | Asset discovery, pet packs, GStreamer playback, Wayland input shaping, physics, and resource footprint |
| [Development & Verification](../../../docs/bot-glance/DEVELOPMENT.md) | Guix dev shell, `justfile` recipes, static gates, i18n checks, and live Wayland testing |
| [Architecture Map](../../../docs/bot-glance/engineering/ARCHITECTURE.md) | Runtime topology, module boundaries, and state ownership |

---

## License & Attribution

- **Code**: Licensed under the [MITNC-1.0](LICENSE) license.
- **Desktop Pet Artwork**: Runtime-compatible with [dsh-pet](https://github.com/PC2005-cloud/dsh-pet) v0.4.14 (code licensed under MIT; assets treated as **CC BY-NC-SA 4.0** — attribution, non-commercial, share-alike). `bot-glance` does **not** bundle or distribute any pet assets; it only reads assets already present on your machine or downloaded on demand to your local data directory.

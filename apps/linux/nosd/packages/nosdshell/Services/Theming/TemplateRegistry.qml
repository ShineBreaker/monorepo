pragma Singleton

import QtQuick
import Quickshell
import Quickshell.Io
import qs.Commons
import qs.Services.System

Singleton {
  id: root

  Component.onCompleted: {
    if (Settings.data.templates.enableUserTheming)
      writeUserTemplatesToml();
    detectInstalledTemplates();
  }

  // ------------------------------------------------------------------
  // 安装探测：设置页把模板分成「已安装 / 未安装」两块，渲染管线只给
  // 已安装的应用写配置。探测以 PATH 里的可执行文件为主（bins），无
  // 二进制的对象（图标主题、配置框架）回落到 home 相对路径（paths）。
  // 条目上没有 detect 的视为系统级目标（GTK/Qt/Kvantum…），永远算已安装。
  // ------------------------------------------------------------------

  // id -> bool。批量探测脚本跑完才填充；之前按未安装处理。
  property var installedMap: ({})

  function detectOf(entry) {
    if (!entry)
      return null;
    if (entry.detect)
      return entry.detect;
    // 终端条目只声明了输出路径，这里按 id 推导二进制名（与本文件
    // terminals 表一一对应；改名时同步）。
    if (entry.templatePath !== undefined) {
      var bins = {
        "foot": ["foot"],
        "ghostty": ["ghostty"],
        "kitty": ["kitty"],
        "alacritty": ["alacritty"],
        "wezterm": ["wezterm"],
        "starship": ["starship"]
      };
      return {
        "bins": bins[entry.id] || [entry.id],
        "paths": []
      };
    }
    return null;
  }

  function isInstalled(id) {
    var entry = findTemplate(id);
    if (!entry)
      return false;
    if (entry.systemTarget)
      return true;
    if (id === "discord")
      return ProgramCheckerService.availableDiscordClients.length > 0;
    if (id === "code")
      return ProgramCheckerService.availableCodeClients.length > 0;
    if (installedMap[id] !== undefined)
      return installedMap[id];
    return false;
  }

  // 统一查找：内置终端 / 内置应用 / 社区应用
  function findTemplate(id) {
    var i;
    for (i = 0; i < terminals.length; i++) {
      if (terminals[i].id === id)
        return terminals[i];
    }
    for (i = 0; i < applications.length; i++) {
      if (applications[i].id === id)
        return applications[i];
    }
    for (i = 0; i < communityApps.length; i++) {
      if (communityApps[i].id === id)
        return communityApps[i];
    }
    return null;
  }

  // 收集全部需要探测的 (id, bins, paths)，生成一个 sh 脚本一次跑完：
  // 每个 id 打印一行 "id=1" 或 "id=0"。探测结果变化时（用户新装了
  // 应用）界面与渲染管线随 installedMap 的赋值一起刷新。
  function detectInstalledTemplates() {
    var probes = [];
    var i;
    function collect(entry) {
      if (!entry || entry.systemTarget)
        return;
      if (["discord", "code"].indexOf(entry.id) >= 0)
        return; // 客户端制探测，ProgramCheckerService 负责
      var d = detectOf(entry);
      if (!d)
        return;
      if ((d.bins && d.bins.length > 0) || (d.paths && d.paths.length > 0)) {
        probes.push({
                      "id": entry.id,
                      "bins": d.bins || [],
                      "paths": d.paths || []
                    });
      }
    }
    for (i = 0; i < terminals.length; i++)
      collect(terminals[i]);
    for (i = 0; i < applications.length; i++)
      collect(applications[i]);
    for (i = 0; i < communityApps.length; i++)
      collect(communityApps[i]);

    var parts = [];
    for (i = 0; i < probes.length; i++) {
      var p = probes[i];
      var checks = [];
      for (var b = 0; b < p.bins.length; b++) {
        checks.push("command -v " + p.bins[b] + " >/dev/null 2>&1");
      }
      for (var q = 0; q < p.paths.length; q++) {
        checks.push("[ -e \"$HOME/" + p.paths[q] + "\" ]");
      }
      if (checks.length === 0)
        continue;
      parts.push("if " + checks.join(" || ") + "; then echo '" + p.id + "=1'; else echo '" + p.id + "=0'; fi");
    }
    installProbeProcess.command = ["sh", "-c", parts.join("; ")];
    installProbeProcess.running = true;
  }

  Process {
    id: installProbeProcess
    running: false
    stdout: StdioCollector {}
    onExited: {
      var map = {};
      var lines = stdout.text.trim().split("\n");
      for (var i = 0; i < lines.length; i++) {
        var kv = lines[i].split("=");
        if (kv.length === 2)
          map[kv[0]] = (kv[1].trim() === "1");
      }
      root.installedMap = map;
      Logger.d("TemplateRegistry", "install detection done:", Object.keys(map).length, "entries probed");
    }
  }

  // 刷新入口（设置页的重查按钮；新装应用后无需重启 shell）
  function refreshInstalled() {
    detectInstalledTemplates();
    ProgramCheckerService.checkAllPrograms();
  }

  // ------------------------------------------------------------------
  // 社区模板目录（上游 noctalia-dev/community-templates + v5 内置的
  // luciole/umbriel，vendored 在 Assets/Templates/community/，清单由
  // Scripts/dev/sync-community-templates.py 生成）。
  // ------------------------------------------------------------------
  property var communityApps: []

  FileView {
    id: catalogFile
    path: `file://${Quickshell.shellDir}/Assets/Templates/community/catalog-community.json`
    printErrors: false
    watchChanges: false
    onLoaded: {
      try {
        var doc = JSON.parse(text());
        root.communityApps = doc.apps || [];
        Logger.i("TemplateRegistry", "community catalog loaded:", root.communityApps.length, "apps");
        // catalog 到位后重跑一次探测，把社区应用纳入 installedMap
        root.detectInstalledTemplates();
      } catch (e) {
        Logger.e("TemplateRegistry", "failed to parse community catalog:", e);
      }
    }
    onLoadFailed: function (error) {
      Logger.w("TemplateRegistry", "community catalog not found:", error);
    }
    Component.onCompleted: reload()
  }

  // Rust helpers (tools/nosd-helpers): PATH install, else the in-tree
  // release binary. Empty until the detector below finishes; the *Cmd
  // builders below return null until then, and callers must tolerate it.
  // There is no script fallback: the python helpers were removed once the
  // Rust ports reached parity.
  property string helpersBin: ""

  function helperCmd(sub, args) {
    if (root.helpersBin !== "")
      return [root.helpersBin, sub].concat(args);
    return null;
  }
  function gtkRefreshCmd(mode) {
    return root.helperCmd("gtk-refresh", [mode]);
  }
  function kdeApplyCmd(scheme) {
    return root.helperCmd("kde-apply-scheme", [scheme]);
  }
  function vscodeCmd(extensionsDir) {
    return root.helperCmd("vscode-themes", [extensionsDir]);
  }
  function khalEventsCmd(startDate, duration) {
    return root.helperCmd("khal-events", [startDate, duration]);
  }
  function edsCheckCmd() {
    return root.helperCmd("eds-check", []);
  }
  function edsCalendarsCmd() {
    return root.helperCmd("eds-calendars", []);
  }
  function edsEventsCmd(startTime, endTime) {
    return root.helperCmd("eds-events", [startTime, endTime]);
  }
  // nosd-theme binary (tools/nosd-theme): PATH install, else the in-tree
  // release binary. Empty until the detector below finishes.
  property string themeBin: ""
  // Command prefix for template-processor invocations: the Rust binary.
  // Same CLI the python implementation had.
  function themeProcessorCmd() {
    return root.themeBin;
  }
  // Shell one-liners for template post_hook entries (evaluated at apply time).
  function gtkRefreshHook(mode) {
    return `${root.helpersBin} gtk-refresh ${mode}`;
  }
  // QML color -> "#rrggbb"，供 shell accent 生成器使用。
  function colorToHex(c) {
    const f = v => Math.round(Math.max(0, Math.min(1, v)) * 255).toString(16).padStart(2, "0");
    return `#${f(c.r)}${f(c.g)}${f(c.b)}`;
  }
  // St（Cinnamon / GNOME Shell）取色注入：扫描已安装主题的 css，把含 accent
  // 字面值的规则重声明到同目录的 nosd-accent.css，主题 css 末尾 @import 它。
  // 只在用户目录安装下有意义（系统级 /usr 不可写），写不进去就保持静态。
  function shellAccentHook(component) {
    if (!root.themeBin)
      return "true";
    const home = Quickshell.env("HOME");
    const accent = root.colorToHex(Colors.mPrimary);
    return ["nosd", "nosd-dark"].map(theme => {
      const dir = `${home}/.local/share/themes/${theme}/${component}`;
      return `${root.themeBin} --shell-accent-out ${dir}/nosd-accent.css --theme-css ${dir}/${component}.css --accent ${accent}`;
    }).join(" && ");
  }
  function kdeApplyHook(scheme) {
    return `${root.helpersBin} kde-apply-scheme ${scheme}`;
  }
  // Shell one-liner for template-apply post_hook entries (evaluated at
  // apply time): `nosd-helpers apply`.
  function applyHook(app, mode) {
    const tail = (mode !== undefined && mode !== "") ? ` ${mode}` : "";
    return `${root.helpersBin} apply ${app}${tail}`;
  }

  Process {
    id: helpersDetectProcess
    command: ["sh", "-c", "command -v nosd-helpers || { for b in release debug; do p=\"" + Quickshell.shellDir + "/tools/nosd-helpers/target/\"$b\"/nosd-helpers\"; [ -x \"$p\" ] && printf '%s' \"$p\" && exit 0; done; }"]
    running: true
    stdout: StdioCollector {}
    onExited: {
      root.helpersBin = stdout.text.trim();
      if (root.helpersBin !== "")
        Logger.i("Theming", "nosd-helpers available:", root.helpersBin);
      else
        Logger.w("Theming", "nosd-helpers not found; theming helpers are unavailable");
      codeResolverProcess.running = root.helpersBin !== "";
      codiumResolverProcess.running = root.helpersBin !== "";
    }
  }

  Process {
    id: themeDetectProcess
    command: ["sh", "-c", "command -v nosd-theme || { for b in release debug; do p=\"" + Quickshell.shellDir + "/tools/nosd-theme/target/\"$b\"/nosd-theme\"; [ -x \"$p\" ] && printf '%s' \"$p\" && exit 0; done; }"]
    running: true
    stdout: StdioCollector {}
    onExited: {
      root.themeBin = stdout.text.trim();
      if (root.themeBin !== "")
        Logger.i("Theming", "nosd-theme available:", root.themeBin);
      else
        Logger.w("Theming", "nosd-theme not found; template processing is unavailable");
    }
  }

  // Dynamically resolved VSCode extension theme paths (all matching nosd extensions)
  property var resolvedCodePaths: []
  property var resolvedCodiumPaths: []

  // Terminal configurations (for wallpaper-based templates)
  // Each terminal must define a postHook that sets up config includes and triggers reload
  readonly property var terminals: [
    {
      "id": "foot",
      "name": "Foot",
      "templatePath": "terminal/foot",
      "predefinedTemplatePath": "terminal/foot-predefined",
      "outputPath": "~/.config/foot/themes/nosdshell",
      "postHook": `${applyHook("foot")}`
    },
    {
      "id": "ghostty",
      "name": "Ghostty",
      "templatePath": "terminal/ghostty",
      "predefinedTemplatePath": "terminal/ghostty-predefined",
      "outputPath": "~/.config/ghostty/themes/nosdshell",
      "postHook": `${applyHook("ghostty")}`
    },
    {
      "id": "kitty",
      "name": "Kitty",
      "templatePath": "terminal/kitty.conf",
      "predefinedTemplatePath": "terminal/kitty-predefined.conf",
      "outputPath": "~/.config/kitty/themes/nosdshell.conf",
      "postHook": `${applyHook("kitty")}`
    },
    {
      "id": "alacritty",
      "name": "Alacritty",
      "templatePath": "terminal/alacritty.toml",
      "predefinedTemplatePath": "terminal/alacritty-predefined.toml",
      "outputPath": "~/.config/alacritty/themes/nosdshell.toml",
      "postHook": `${applyHook("alacritty")}`
    },
    {
      "id": "wezterm",
      "name": "Wezterm",
      "templatePath": "terminal/wezterm.toml",
      "predefinedTemplatePath": "terminal/wezterm-predefined.toml",
      "outputPath": "~/.config/wezterm/colors/nosDshell.toml",
      "postHook": `${applyHook("wezterm")}`
    },
    {
      "id": "starship",
      "name": "Starship",
      "templatePath": "terminal/starship.toml",
      "predefinedTemplatePath": "terminal/starship-predefined.toml",
      "outputPath": "~/.cache/nosdshell/starship-palette.toml",
      "postHook": `${applyHook("starship")}`
    }
  ]

  // Application configurations - consolidated from Theming + AppThemeService
  readonly property var applications: [
    {
      "id": "gtk",
      "name": "GTK",
      "category": "system",
      "systemTarget": true,
      "input": "gtk4.css",
      "outputs": [
        {
          "path": "~/.config/gtk-3.0/nosd.css",
          "input": "gtk3.css"
        },
        {
          "path": "~/.config/gtk-4.0/nosd.css",
          "input": "gtk4.css"
        }
      ],
      "postProcess": mode => root.gtkRefreshHook(mode)
    },
    {
      "id": "qt",
      "name": "Qt",
      "category": "system",
      "systemTarget": true,
      "input": "qtct.conf",
      "outputs": [
        {
          "path": "~/.config/qt5ct/colors/nosdshell.conf"
        },
        {
          "path": "~/.config/qt6ct/colors/nosdshell.conf"
        }
      ]
    },
    {
      // Kvantum 主题与 nosDshell 统一令牌（spec/tokens.toml）由 tools/gen-themes.py 生成，
      // 颜色由壁纸调色板代入；浅色目录内同时部署 nosd + nosdDark。
      "id": "kvantum",
      "name": "Kvantum",
      "category": "system",
      "systemTarget": true,
      "input": "kvantum-nosd.svg",
      "outputs": [
        {
          "path": "~/.config/Kvantum/nosd/nosd.svg"
        },
        {
          "path": "~/.config/Kvantum/nosd/nosdDark.svg",
          "input": "kvantum-nosd-dark.svg"
        }
      ]
    },
    {
      "id": "flea",
      "name": "Flea",
      "category": "system",
      "systemTarget": true,
      "input": "flea-colors.toml",
      "outputs": [
        {
          "path": "$XDG_CONFIG_HOME/flea/colors.toml"
        },
        {
          // Flea 的用户级 shell 覆盖读 ~/.config/omarchy/shell.toml
          // （docs/appearance.md、src/theme/watch.rs）。
          "path": "~/.config/omarchy/shell.toml",
          "input": "flea-shell.toml"
        }
      ]
    },
    {
      // guix-center 的桌面同调契约（docs/guix-center/DESIGN.md §主题注入
      // 管道）：$XDG_STATE_HOME/guix-center/theme.json，light/dark 各一组
      // MD3 角色；应用每 2 秒热读该文件。此前靠 user-templates 手工接入，
      // 现在作为内置模板随 activeTemplates 一起生成。
      "id": "guix-center",
      "name": "Guix Center",
      "category": "system",
      "detect": {
        "bins": ["guix-center"],
        "paths": [".local/state/guix-center"]
      },
      "input": "guix-center.json",
      "outputs": [
        {
          "path": "$XDG_STATE_HOME/guix-center/theme.json"
        }
      ]
    },
    {
      // dsh-glance 的 [theme] 只认 config.toml 里的 palette/custom_colors
      // （docs/dsh-glance/SPEC.md §4.6）；模板渲染 24 色 base24 数组到
      // nosdshell-theme.json，post hook 把 [theme] 段同步成 palette=custom。
      "id": "dsh-glance",
      "name": "dsh-glance",
      "category": "ai",
      "detect": {
        "bins": ["dsh-glance"],
        "paths": [".config/dsh-glance"]
      },
      "input": "dsh-glance-theme.json",
      "outputs": [
        {
          "path": "$XDG_CONFIG_HOME/dsh-glance/nosdshell-theme.json"
        }
      ],
      "postProcess": () => `bash '{{ config_dir }}/dsh-glance-apply.sh'`
    },
    {
      // Alma 的自定义主题走官方 REST API（api-spec.md / theme-creator
      // skill）：base30 界面角色 + base16 语法/终端角色，深/浅各存一条
      // custom 记录。模板渲染两条记录到 state 暂存文件，post hook 调
      // /api/custom-themes 与 /api/settings 落地并选择 custom:<name>。
      "id": "alma",
      "name": "Alma",
      "category": "ai",
      "detect": {
        "bins": ["alma"],
        "paths": [".config/alma"]
      },
      "input": "alma-theme.json",
      "outputs": [
        {
          "path": "$XDG_STATE_HOME/nosdshell/alma-theme.json"
        }
      ],
      "postProcess": () => `bash '{{ config_dir }}/alma-apply.sh'`
    },
    {
      // pi 的用户主题目录是 <agent-dir>/themes/（docs/themes.md）；本机
      // PI_CODING_AGENT_DIR=$XDG_CONFIG_HOME/pi，所以固定渲染到 XDG 配置目录。
      // 社区 pi-agent 模板写死 ~/.pi/agent，已在 _overrides.toml 的
      // overlap 中让位给这个内置版本。
      "id": "pi-agent",
      "name": "Pi Agent",
      "category": "ai",
      "detect": {
        "bins": ["pi"],
        "paths": [".pi", ".config/pi"]
      },
      "input": "pi-theme.json",
      "outputs": [
        {
          "path": "$XDG_CONFIG_HOME/pi/themes/nosdshell.json"
        }
      ],
      "postProcess": () => `bash '{{ config_dir }}/pi-apply.sh'`
    },
    {
      "id": "shell-cinnamon",
      "name": "Cinnamon 取色",
      "category": "system",
      "systemTarget": true,
      "input": "shell-accent.css",
      "outputs": [
        {
          "path": "~/.local/share/themes/nosd/cinnamon/nosd-accent.css"
        },
        {
          "path": "~/.local/share/themes/nosd-dark/cinnamon/nosd-accent.css",
          "postProcess": false
        }
      ],
      "postProcess": () => root.shellAccentHook("cinnamon")
    },
    {
      "id": "shell-gnome",
      "name": "GNOME Shell 取色",
      "category": "system",
      "systemTarget": true,
      "input": "shell-accent.css",
      "outputs": [
        {
          "path": "~/.local/share/themes/nosd/gnome-shell/nosd-accent.css"
        },
        {
          "path": "~/.local/share/themes/nosd-dark/gnome-shell/nosd-accent.css",
          "postProcess": false
        }
      ],
      "postProcess": () => root.shellAccentHook("gnome-shell")
    },
    {
      "id": "kvantum-config",
      "name": "Kvantum 配置",
      "category": "system",
      "systemTarget": true,
      "input": "kvantum-nosd.kvconfig",
      "outputs": [
        {
          "path": "~/.config/Kvantum/nosd/nosd.kvconfig"
        },
        {
          "path": "~/.config/Kvantum/nosd/nosdDark.kvconfig",
          "input": "kvantum-nosd-dark.kvconfig"
        }
      ]
    },
    {
      "id": "kcolorscheme",
      "name": "KColorScheme",
      "category": "system",
      "systemTarget": true,
      "input": "kcolorscheme.colors",
      "outputs": [
        {
          "path": "~/.local/share/color-schemes/nosd.colors"
        }
      ],
      "postProcess": () => root.kdeApplyHook("nosd")
    },
    {
      "id": "fuzzel",
      "name": "Fuzzel",
      "category": "launcher",
      "detect": {
        "bins": ["fuzzel"],
        "paths": []
      },
      "input": "fuzzel.conf",
      "outputs": [
        {
          "path": "~/.config/fuzzel/themes/nosdshell"
        }
      ],
      "postProcess": () => `${applyHook("fuzzel")}`
    },
    {
      "id": "vicinae",
      "name": "Vicinae",
      "category": "launcher",
      "detect": {
        "bins": ["vicinae"],
        "paths": []
      },
      "input": "vicinae.toml",
      "outputs": [
        {
          "path": "~/.local/share/vicinae/themes/nosdshell.toml"
        }
      ],
      "postProcess": () => `cp --update=none ${Quickshell.shellDir}/Assets/nosdshell.svg ~/.local/share/vicinae/themes/nosdshell.svg && ${applyHook("vicinae")}`
    },
    {
      "id": "walker",
      "name": "Walker",
      "category": "launcher",
      "detect": {
        "bins": ["walker"],
        "paths": []
      },
      "input": "walker.css",
      "outputs": [
        {
          "path": "~/.config/walker/themes/nosdshell/style.css"
        }
      ],
      "postProcess": () => `${applyHook("walker")}`
    },
    {
      "id": "pywalfox",
      "name": "Pywalfox",
      "category": "browser",
      "detect": {
        "bins": ["pywalfox"],
        "paths": [".mozilla"]
      },
      "input": "pywalfox.json",
      "outputs": [
        {
          "path": "~/.cache/wal/colors.json"
        }
      ],
      "postProcess": mode => `${applyHook("pywalfox", mode)}`
    } // CONSOLIDATED DISCORD CLIENTS
    ,
    {
      "id": "discord",
      "name": "Discord",
      "category": "misc",
      "input": ["discord-midnight.css", "discord-material.css"],
      "clients": [
        {
          "name": "vesktop",
          "path": "~/.config/vesktop"
        },
        {
          "name": "webcord",
          "path": "~/.config/webcord"
        },
        {
          "name": "armcord",
          "path": "~/.config/armcord"
        },
        {
          "name": "equibop",
          "path": "~/.config/equibop"
        },
        {
          "name": "equicord",
          "path": "~/.config/Equicord"
        },
        {
          "name": "lightcord",
          "path": "~/.config/lightcord"
        },
        {
          "name": "dorion",
          "path": "~/.config/dorion"
        },
        {
          "name": "vencord",
          "path": "~/.config/Vencord"
        },
        {
          "name": "vencord-flatpak",
          "path": "~/.var/app/com.discordapp.Discord/config/Vencord"
        },
        {
          "name": "betterdiscord",
          "path": "~/.config/BetterDiscord"
        }
      ]
    },
    {
      "id": "code",
      "name": "VSCode",
      "category": "editor",
      "input": "code.json",
      "clients": [
        {
          "name": "code",
          "path": "~/.vscode/extensions/nosd.nosdtheme-0.0.5/themes/NosdTheme-color-theme.json"
        },
        {
          "name": "codium",
          "path": "~/.vscode-oss/extensions/nosd.nosdtheme-0.0.5-universal/themes/NosdTheme-color-theme.json"
        }
      ]
    },
    {
      "id": "zed",
      "name": "Zed",
      "category": "editor",
      "detect": {
        "bins": ["zed", "zeditor"],
        "paths": []
      },
      "input": "zed.json",
      "outputs": [
        {
          "path": "~/.config/zed/themes/nosdshell.json"
        }
      ]
    },
    {
      "id": "helix",
      "name": "Helix",
      "category": "editor",
      "detect": {
        "bins": ["hx", "helix"],
        "paths": []
      },
      "input": "helix.toml",
      "outputs": [
        {
          "path": "~/.config/helix/themes/nosdshell.toml"
        }
      ]
    },
    {
      "id": "gitui",
      "name": "GitUI",
      "category": "editor",
      "detect": {
        "bins": ["gitui"],
        "paths": [".config/gitui"]
      },
      "input": "gitui-theme.ron",
      "outputs": [
        {
          "path": "$XDG_CONFIG_HOME/gitui/theme.ron"
        },
        {
          "path": "$XDG_CONFIG_HOME/gitui/nosdshell.tmTheme",
          "input": "gitui.tmTheme"
        }
      ]
    },
    {
      "id": "fish",
      "name": "fish",
      "category": "terminal",
      "detect": {
        "bins": ["fish"],
        "paths": [".config/fish"]
      },
      "input": "fish.theme",
      "outputs": [
        {
          "path": "$XDG_CONFIG_HOME/fish/themes/nosdshell.theme"
        }
      ],
      "postProcess": () => `bash '{{ config_dir }}/fish-apply.sh'`
    },
    {
      "id": "atuin",
      "name": "Atuin",
      "category": "terminal",
      "detect": {
        "bins": ["atuin"],
        "paths": [".config/atuin"]
      },
      "input": "atuin-theme.toml",
      "outputs": [
        {
          "path": "$XDG_CONFIG_HOME/atuin/themes/nosdshell.toml"
        }
      ],
      "postProcess": () => `bash '{{ config_dir }}/atuin-apply.sh'`
    },
    {
      "id": "spicetify",
      "name": "Spicetify",
      "category": "audio",
      "detect": {
        "bins": ["spicetify"],
        "paths": []
      },
      "input": "spicetify.ini",
      "outputs": [
        {
          "path": "~/.config/spicetify/Themes/Comfy/color.ini"
        }
      ],
      "postProcess": () => `spicetify -q apply --no-restart`
    },
    {
      "id": "telegram",
      "name": "Telegram",
      "category": "misc",
      "detect": {
        "bins": ["telegram-desktop"],
        "paths": [".var/app/org.telegram.desktop"]
      },
      "input": "telegram.tdesktop-theme",
      "outputs": [
        {
          "path": "~/.config/telegram-desktop/themes/nosdshell.tdesktop-theme"
        }
      ]
    },
    {
      "id": "zenBrowser",
      "name": "Zen Browser",
      "category": "browser",
      "detect": {
        "bins": ["zen", "zen-browser"],
        "paths": [".zen", ".config/zen"]
      },
      "input": "zen-browser/zen-userChrome.css",
      "outputs": [
        {
          "path": "~/.cache/nosdshell/zen-browser/zen-userChrome.css"
        },
        {
          "path": "~/.cache/nosdshell/zen-browser/zen-userContent.css",
          "input": "zen-browser/zen-userContent.css"
        }
      ],
      "postProcess": ()
                     => "sh -c 'CSS_CHROME=\"$HOME/.cache/nosdshell/zen-browser/zen-userChrome.css\"; CSS_CONTENT=\"$HOME/.cache/nosdshell/zen-browser/zen-userContent.css\"; LINE_CHROME=\"@import \\\"$CSS_CHROME\\\";\"; LINE_CONTENT=\"@import \\\"$CSS_CONTENT\\\";\"; find \"$HOME/.config/zen\" \"$HOME/.zen\" -mindepth 2 -maxdepth 2 -type d -name chrome -print0 2>/dev/null | while IFS= read -r -d \"\" dir; do USER_CHROME=\"$dir/userChrome.css\"; USER_CONTENT=\"$dir/userContent.css\"; mkdir -p \"$dir\"; touch \"$USER_CHROME\" \"$USER_CONTENT\"; sed -i \"/zen-browser\\/zen-userChrome\\.css/d\" \"$USER_CHROME\"; sed -i \"/zen-browser\\/zen-userContent\\.css/d\" \"$USER_CONTENT\"; if ! grep -Fq \"$LINE_CHROME\" \"$USER_CHROME\"; then printf \"%s\\n\" \"$LINE_CHROME\" >> \"$USER_CHROME\"; fi; if ! grep -Fq \"$LINE_CONTENT\" \"$USER_CONTENT\"; then printf \"%s\\n\" \"$LINE_CONTENT\" >> \"$USER_CONTENT\"; fi; done'"
    },
    {
      "id": "cava",
      "name": "Cava",
      "category": "audio",
      "detect": {
        "bins": ["cava"],
        "paths": []
      },
      "input": "cava.ini",
      "outputs": [
        {
          "path": "~/.config/cava/themes/nosdshell"
        }
      ],
      "postProcess": () => `${applyHook("cava")}`
    },
    {
      "id": "yazi",
      "name": "Yazi",
      "category": "misc",
      "detect": {
        "bins": ["yazi"],
        "paths": []
      },
      "input": "yazi.toml",
      "outputs": [
        {
          "path": "~/.config/yazi/flavors/nosdshell.yazi/flavor.toml"
        }
      ],
      "postProcess": () => `${applyHook("yazi")}`
    },
    {
      "id": "emacs",
      "name": "Emacs",
      "category": "editor",
      // Emacs 27+（含 Neomacs）把 ~/.config/emacs 当 XDG 用户目录；主题固定
      // 写到 $XDG_CONFIG_HOME/emacs/theme/，不再按 doom/modern/traditional
      // 逐个客户端目录分发。
      "detect": {
        "bins": ["emacs", "emacsclient", "neomacs", "neomacsclient"],
        "paths": [".config/emacs", ".emacs.d"]
      },
      "input": "emacs.el",
      "outputs": [
        {
          "path": "$XDG_CONFIG_HOME/emacs/theme/nosdshell-theme.el"
        }
      ],
      "postProcess": () => `bash '{{ config_dir }}/emacs-apply.sh'`
    },
    {
      "id": "labwc",
      "name": "Labwc",
      "category": "compositor",
      "detect": {
        "bins": ["labwc"],
        "paths": []
      },
      "input": "labwc.conf",
      "outputs": [
        {
          "path": "~/.config/labwc/themerc-override"
        }
      ],
      "postProcess": () => `${applyHook("labwc")}`
    },
    {
      "id": "niri",
      "name": "Niri",
      "category": "compositor",
      "detect": {
        "bins": ["niri"],
        "paths": []
      },
      "input": "niri.kdl",
      "outputs": [
        {
          "path": "~/.config/niri/nosdshell.kdl"
        }
      ],
      "postProcess": () => `${applyHook("niri")}`
    },
    {
      "id": "sway",
      "name": "Sway",
      "category": "compositor",
      "detect": {
        "bins": ["sway"],
        "paths": []
      },
      "input": "sway",
      "outputs": [
        {
          "path": "~/.config/sway/nosdshell"
        }
      ],
      "postProcess": () => `${applyHook("sway")}`
    },
    {
      "id": "scroll",
      "name": "Scroll",
      "category": "compositor",
      "detect": {
        "bins": ["scroll"],
        "paths": []
      },
      "input": "scroll",
      "outputs": [
        {
          "path": "~/.config/scroll/nosdshell"
        }
      ],
      "postProcess": () => `${applyHook("scroll")}`
    },
    {
      "id": "hyprland",
      "name": "Hyprland",
      "category": "compositor",
      "detect": {
        "bins": ["Hyprland", "hyprland"],
        "paths": []
      },
      "input": "hyprland.conf",
      "outputs": [
        {
          "path": "~/.config/hypr/nosdshell/nosdshell-colors.conf",
          "postProcess": false
        },
        {
          "path": "~/.config/hypr/nosdshell/nosdshell-colors.lua",
          "input": "hyprland.lua"
        },
      ],
      "postProcess": () => `${applyHook("hyprland")}`
    },
    {
      "id": "hyprtoolkit",
      "name": "Hyprtoolkit",
      "category": "system",
      "detect": {
        "bins": [],
        "paths": [".config/hypr"]
      },
      "input": "hyprtoolkit.conf",
      "outputs": [
        {
          "path": "~/.config/hypr/hyprtoolkit.conf"
        }
      ]
    },
    {
      "id": "mango",
      "name": "Mango",
      "category": "compositor",
      "detect": {
        "bins": ["mangowc", "mango"],
        "paths": []
      },
      "input": "mango.conf",
      "outputs": [
        {
          "path": "~/.config/mango/nosdshell.conf"
        }
      ],
      "postProcess": () => `${applyHook("mango")}`
    },
    {
      "id": "btop",
      "name": "btop",
      "category": "misc",
      "detect": {
        "bins": ["btop"],
        "paths": []
      },
      "input": "btop.theme",
      "outputs": [
        {
          "path": "~/.config/btop/themes/nosdshell.theme"
        }
      ],
      "postProcess": () => `${applyHook("btop")}`
    },
    {
      "id": "zathura",
      "name": "Zathura",
      "category": "misc",
      "detect": {
        "bins": ["zathura"],
        "paths": [".var/app/org.pwmt.zathura"]
      },
      "input": "zathurarc",
      "outputs": [
        {
          "path": "~/.config/zathura/nosdshellrc"
        }
      ],
      "postProcess": () => `${applyHook("zathura")}`
    },
    {
      "id": "steam",
      "name": "Steam",
      "category": "misc",
      "detect": {
        "bins": ["steam"],
        "paths": [".steam", ".var/app/com.valvesoftware.Steam"]
      },
      "input": "steam.css",
      "outputs": [
        {
          "path": "~/.steam/steam/steamui/skins/Material-Theme/css/main/colors/matugen.css"
        }
      ]
    }
  ]

  // Extract Discord clients for ProgramCheckerService compatibility
  readonly property var discordClients: {
    var clients = [];
    var discordApp = applications.find(app => app.id === "discord");
    if (discordApp && discordApp.clients) {
      discordApp.clients.forEach(client => {
        clients.push({
                       "name": client.name,
                       "configPath": client.path,
                       "themePath": `${client.path}/themes/nosdshell.theme.css`
                     });
      });
    }
    return clients;
  }

  // Get resolved theme paths for a code client (returns array of all matching paths)
  function resolvedCodeClientPaths(clientName) {
    if (clientName === "code")
      return resolvedCodePaths;
    if (clientName === "codium")
      return resolvedCodiumPaths;
    return [];
  }

  // Extract Code clients for ProgramCheckerService compatibility
  readonly property var codeClients: {
    var clients = [];
    var codeApp = applications.find(app => app.id === "code");
    if (codeApp && codeApp.clients) {
      codeApp.clients.forEach(client => {
        // Extract base config directory from theme path
        var themePath = client.path;
        var baseConfigDir = "";
        if (client.name === "code") {
          // For VSCode: ~/.vscode/extensions/... -> ~/.vscode
          baseConfigDir = "~/.vscode";
        } else if (client.name === "codium") {
          // For VSCodium: ~/.vscode-oss/extensions/... -> ~/.vscode-oss
          baseConfigDir = "~/.vscode-oss";
        }
        clients.push({
                       "name": client.name,
                       "configPath": baseConfigDir,
                       "themePath": "" // resolved dynamically via resolvedCodeClientPaths()
                     });
      });
    }
    return clients;
  }

  // Resolve VSCode extension paths dynamically (after helpers detection,
  // so resolution is skipped when the Rust binary is unavailable)
  Process {
    id: codeResolverProcess
    command: root.vscodeCmd("~/.vscode/extensions")
    running: false
    property var paths: []
    stdout: SplitParser {
      onRead: data => {
        var line = data.trim();
        if (line)
          codeResolverProcess.paths.push(line);
      }
    }
    onExited: {
      root.resolvedCodePaths = paths;
    }
  }

  Process {
    id: codiumResolverProcess
    command: root.vscodeCmd("~/.vscode-oss/extensions")
    running: false
    property var paths: []
    stdout: SplitParser {
      onRead: data => {
        var line = data.trim();
        if (line)
          codiumResolverProcess.paths.push(line);
      }
    }
    onExited: {
      root.resolvedCodiumPaths = paths;
    }
  }
  // Build user templates TOML content
  function buildUserTemplatesToml() {
    var lines = [];
    lines.push("[config]");
    lines.push("");
    lines.push("[templates]");
    lines.push("");
    lines.push("# User-defined templates");
    lines.push("# Add your custom templates below");
    lines.push("# Example:");
    lines.push("# [templates.myapp]");
    lines.push("# input_path = \"~/.config/nosdshell/templates/myapp.css\"");
    lines.push("# output_path = \"~/.config/myapp/theme.css\"");
    lines.push("# post_hook = \"myapp --reload-theme\"");
    lines.push("");
    lines.push("# Remove this section and add your own templates");
    lines.push("#[templates.placeholder]");
    lines.push("#input_path = \"" + Quickshell.shellDir + "/Assets/Templates/nosdshell.json\"");
    lines.push("#output_path = \"" + Settings.cacheDir + "placeholder.json\"");
    lines.push("");

    return lines.join("\n") + "\n";
  }

  // Write user templates TOML file (moved from Theming)
  function writeUserTemplatesToml() {
    var userConfigPath = Settings.configDir + "user-templates.toml";

    // Check if file already exists
    fileCheckProcess.command = ["test", "-s", userConfigPath];
    fileCheckProcess.running = true;
  }

  function doWriteUserTemplatesToml() {
    var userConfigPath = Settings.configDir + "user-templates.toml";
    var configContent = buildUserTemplatesToml();
    var userConfigPathEsc = userConfigPath.replace(/'/g, "'\\''");
    var configDirEsc = Settings.configDir.replace(/'/g, "'\\''");

    // Combine mkdir and write in a single script to avoid race condition
    var script = `mkdir -p '${configDirEsc}' && cat > '${userConfigPathEsc}' << 'EOF'\n`;
    script += configContent;
    script += "EOF\n";
    fileWriteProcess.command = ["sh", "-c", script];
    fileWriteProcess.running = true;
  }

  // Process for checking if user templates file exists and is non-empty
  Process {
    id: fileCheckProcess
    running: false

    onExited: function (exitCode) {
      if (exitCode === 0) {
        // File exists and is non-empty, skip creation
        Logger.d("TemplateRegistry", "User templates config already exists, skipping creation");
      } else {
        // File doesn't exist or is empty, create it
        doWriteUserTemplatesToml();
      }
    }
  }

  // Process for writing user templates file with error reporting
  Process {
    id: fileWriteProcess
    running: false

    onExited: function (exitCode) {
      if (exitCode === 0) {
        Logger.d("TemplateRegistry", "User templates config written to:", Settings.configDir + "user-templates.toml");
      } else {
        Logger.e("TemplateRegistry", "Failed to write user templates config (exit code:", exitCode + ")");
      }
    }
  }
}

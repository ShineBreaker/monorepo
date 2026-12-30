pragma Singleton

import Nosd.Core 1.0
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

  // 收集全部需要探测的 (id, bins, paths)，交给 daemon 一次完成 PATH/home 探测。
  function detectInstalledTemplates() {
    var probes = [];
    var i;
    function collect(entry) {
      if (!entry || entry.systemTarget)
        return;
      if (["discord", "code"].indexOf(entry.id) >= 0)
        return;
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
    if (!NosdCore.connected) {
      root.installedMap = {};
      return;
    }
    NosdCore.call("theme.detect_installed", {
      "probes": probes
    }, function (ok, result, error) {
      if (!ok || !result) {
        if (error)
          Logger.w("ThemeCatalog", "install detection failed: " + error);
        return;
      }
      root.installedMap = result;
      Logger.d("ThemeCatalog", "install detection done:", Object.keys(result).length, "entries probed");
    });
  }

  Connections {
    target: NosdCore
    function onConnectedChanged() {
      if (NosdCore.connected) {
        root.detectInstalledTemplates();
        if (Settings.data.templates.enableUserTheming)
          root.writeUserTemplatesToml();
      }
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
        Logger.i("ThemeCatalog", "community catalog loaded:", root.communityApps.length, "apps");
        // catalog 到位后重跑一次探测，把社区应用纳入 installedMap
        root.detectInstalledTemplates();
      } catch (e) {
        Logger.e("ThemeCatalog", "failed to parse community catalog:", e);
      }
    }
    onLoadFailed: function (error) {
      Logger.w("ThemeCatalog", "community catalog not found:", error);
    }
    Component.onCompleted: reload()
  }

  function resolvedCodeClientPaths(clientName) {
    return NosdHelpers.resolvedCodeClientPaths(clientName);
  }

  // Terminal configurations (for wallpaper-based templates)
  // Each terminal must define a postHook that sets up config includes and triggers reload
  readonly property var terminals: [
    {
      "id": "foot",
      "name": "Foot",
      "templatePath": "terminal/foot",
      "predefinedTemplatePath": "terminal/foot-predefined",
      "outputPath": "~/.config/foot/themes/nosdshell",
      "postHook": `${NosdHelpers.applyHook("foot")}`
    },
    {
      "id": "ghostty",
      "name": "Ghostty",
      "templatePath": "terminal/ghostty",
      "predefinedTemplatePath": "terminal/ghostty-predefined",
      "outputPath": "~/.config/ghostty/themes/nosdshell",
      "postHook": `${NosdHelpers.applyHook("ghostty")}`
    },
    {
      "id": "kitty",
      "name": "Kitty",
      "templatePath": "terminal/kitty.conf",
      "predefinedTemplatePath": "terminal/kitty-predefined.conf",
      "outputPath": "~/.config/kitty/themes/nosdshell.conf",
      "postHook": `${NosdHelpers.applyHook("kitty")}`
    },
    {
      "id": "alacritty",
      "name": "Alacritty",
      "templatePath": "terminal/alacritty.toml",
      "predefinedTemplatePath": "terminal/alacritty-predefined.toml",
      "outputPath": "~/.config/alacritty/themes/nosdshell.toml",
      "postHook": `${NosdHelpers.applyHook("alacritty")}`
    },
    {
      "id": "wezterm",
      "name": "Wezterm",
      "templatePath": "terminal/wezterm.toml",
      "predefinedTemplatePath": "terminal/wezterm-predefined.toml",
      "outputPath": "~/.config/wezterm/colors/nosDshell.toml",
      "postHook": `${NosdHelpers.applyHook("wezterm")}`
    },
    {
      "id": "starship",
      "name": "Starship",
      "templatePath": "terminal/starship.toml",
      "predefinedTemplatePath": "terminal/starship-predefined.toml",
      "outputPath": "~/.cache/nosdshell/starship-palette.toml",
      "postHook": `${NosdHelpers.applyHook("starship")}`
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
      "postProcess": mode => NosdHelpers.gtkRefreshHook(mode)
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
      // bot-glance 的 [theme] 只认 config.toml 里的 palette/custom_colors
      // （docs/bot-glance/SPEC.md §4.6）；模板渲染 24 色 base24 数组到
      // nosdshell-theme.json，post hook 把 [theme] 段同步成 palette=custom。
      "id": "bot-glance",
      "name": "bot-glance",
      "category": "ai",
      "detect": {
        "bins": ["bot-glance"],
        "paths": [".config/bot-glance"]
      },
      "input": "bot-glance-theme.json",
      "outputs": [
        {
          "path": "$XDG_CONFIG_HOME/bot-glance/nosdshell-theme.json"
        }
      ],
      "postProcess": () => `bash '{{ config_dir }}/bot-glance-apply.sh'`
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
      "postProcess": () => "@nosd-shell-accent cinnamon"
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
      "postProcess": () => "@nosd-shell-accent gnome-shell"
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
      "postProcess": () => NosdHelpers.kdeApplyHook("nosd")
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
      "postProcess": () => `${NosdHelpers.applyHook("fuzzel")}`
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
      "postProcess": () => `cp --update=none ${Quickshell.shellDir}/Assets/nosdshell.svg ~/.local/share/vicinae/themes/nosdshell.svg && ${NosdHelpers.applyHook("vicinae")}`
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
      "postProcess": () => `${NosdHelpers.applyHook("walker")}`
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
      "postProcess": mode => `${NosdHelpers.applyHook("pywalfox", mode)}`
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
      "postProcess": () => `${NosdHelpers.applyHook("cava")}`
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
      "postProcess": () => `${NosdHelpers.applyHook("yazi")}`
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
      "postProcess": () => `${NosdHelpers.applyHook("labwc")}`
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
      "postProcess": () => `${NosdHelpers.applyHook("niri")}`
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
      "postProcess": () => `${NosdHelpers.applyHook("sway")}`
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
      "postProcess": () => `${NosdHelpers.applyHook("scroll")}`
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
      "postProcess": () => `${NosdHelpers.applyHook("hyprland")}`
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
      "postProcess": () => `${NosdHelpers.applyHook("mango")}`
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
      "postProcess": () => `${NosdHelpers.applyHook("btop")}`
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
      "postProcess": () => `${NosdHelpers.applyHook("zathura")}`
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


  function writeUserTemplatesToml() {
    if (!NosdCore.connected)
      return;
    NosdCore.call("theme.ensure_user_templates", {
      "path": Settings.configDir + "user-templates.toml",
      "content": buildUserTemplatesToml()
    }, function (ok, result, error) {
      if (!ok) {
        Logger.e("ThemeCatalog", "Failed to write user templates config: " + (error || "unknown"));
        return;
      }
      if (result && result.written)
        Logger.d("ThemeCatalog", "User templates config written to:", result.path);
    });
  }
}

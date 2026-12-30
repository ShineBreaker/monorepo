pragma Singleton

import QtQuick
import Quickshell
import Quickshell.Io
import qs.Commons

/**
 * 临时兼容单例：仍被 DarkModeService / Calendar / ProgramCheckerService /
 * ColorSchemeService 使用的 nosd-helpers 路径与客户端元数据。
 * 待对应域迁入 daemon 后连同调用方一起删除。
 */
Singleton {
  id: root

  property string helpersBin: ""
  property var resolvedCodePaths: []
  property var resolvedCodiumPaths: []

  Process {
    id: helpersDetectProcess
    command: ["sh", "-c", "command -v nosd-helpers || { for b in release debug; do p=\"" + Quickshell.shellDir + "/tools/nosd-helpers/target/\"$b\"/nosd-helpers\"; [ -x \"$p\" ] && printf '%s' \"$p\" && exit 0; done; }"]
    running: true
    stdout: StdioCollector {}
    onExited: {
      root.helpersBin = stdout.text.trim();
      if (root.helpersBin !== "")
        Logger.i("NosdHelpers", "nosd-helpers available:", root.helpersBin);
      else
        Logger.w("NosdHelpers", "nosd-helpers not found; legacy helpers are unavailable");
      codeResolverProcess.running = root.helpersBin !== "";
      codiumResolverProcess.running = root.helpersBin !== "";
    }
  }

  Process {
    id: codeResolverProcess
    command: root.vscodeCmd("~/.vscode/extensions")
    running: false
    property var paths: []
    stdout: SplitParser {
      onRead: data => {
        const line = data.trim();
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
        const line = data.trim();
        if (line)
          codiumResolverProcess.paths.push(line);
      }
    }
    onExited: {
      root.resolvedCodiumPaths = paths;
    }
  }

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

  function gtkRefreshHook(mode) {
    return `${root.helpersBin} gtk-refresh ${mode}`;
  }

  function kdeApplyHook(scheme) {
    return `${root.helpersBin} kde-apply-scheme ${scheme}`;
  }

  function applyHook(app, mode) {
    const tail = (mode !== undefined && mode !== "") ? ` ${mode}` : "";
    return `${root.helpersBin} apply ${app}${tail}`;
  }

  readonly property var discordClients: [
    {
      "name": "vesktop",
      "configPath": "~/.config/vesktop",
      "themePath": "~/.config/vesktop/themes/nosdshell.theme.css"
    },
    {
      "name": "webcord",
      "configPath": "~/.config/webcord",
      "themePath": "~/.config/webcord/themes/nosdshell.theme.css"
    },
    {
      "name": "armcord",
      "configPath": "~/.config/armcord",
      "themePath": "~/.config/armcord/themes/nosdshell.theme.css"
    },
    {
      "name": "equibop",
      "configPath": "~/.config/equibop",
      "themePath": "~/.config/equibop/themes/nosdshell.theme.css"
    },
    {
      "name": "equicord",
      "configPath": "~/.config/Equicord",
      "themePath": "~/.config/Equicord/themes/nosdshell.theme.css"
    },
    {
      "name": "lightcord",
      "configPath": "~/.config/lightcord",
      "themePath": "~/.config/lightcord/themes/nosdshell.theme.css"
    },
    {
      "name": "dorion",
      "configPath": "~/.config/dorion",
      "themePath": "~/.config/dorion/themes/nosdshell.theme.css"
    },
    {
      "name": "vencord",
      "configPath": "~/.config/Vencord",
      "themePath": "~/.config/Vencord/themes/nosdshell.theme.css"
    },
    {
      "name": "vencord-flatpak",
      "configPath": "~/.var/app/com.discordapp.Discord/config/Vencord",
      "themePath": "~/.var/app/com.discordapp.Discord/config/Vencord/themes/nosdshell.theme.css"
    },
    {
      "name": "betterdiscord",
      "configPath": "~/.config/BetterDiscord",
      "themePath": "~/.config/BetterDiscord/themes/nosdshell.theme.css"
    }
  ]

  readonly property var codeClients: [
    {
      "name": "code",
      "configPath": "~/.vscode",
      "themePath": ""
    },
    {
      "name": "codium",
      "configPath": "~/.vscode-oss",
      "themePath": ""
    }
  ]

  function resolvedCodeClientPaths(clientName) {
    if (clientName === "code")
      return root.resolvedCodePaths;
    if (clientName === "codium")
      return root.resolvedCodiumPaths;
    return [];
  }
}

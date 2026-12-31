pragma Singleton

import Nosd.Core 1.0
import QtQuick
import Quickshell
import qs.Commons

/**
 * 合成器域的纯 UI 派生与启动辅助：不持有状态、不轮询、不开进程、不连 socket。
 * 合成器状态、工作区/窗口列表与动作全部由 Nosd.Core 的 compositor.* topic / RPC 提供。
 */
Singleton {
  id: root

  readonly property var compositorState: NosdCore.topic("compositor.state").data
  readonly property bool isNiri: compositorState.isNiri === true
  readonly property bool isSway: compositorState.isSway === true
  readonly property bool blurSupported: compositorState.blurSupported !== false

  function getDisplayInfo(displayName) {
    if (!displayName)
      return null;
    const scales = compositorState.displayScales || {};
    return scales[displayName] || null;
  }

  function getDisplayScale(displayName) {
    const info = getDisplayInfo(displayName);
    return (info && info.scale) ? info.scale : 1.0;
  }

  function getDisplayTotalSize(displayName) {
    const info = getDisplayInfo(displayName);
    if (!info)
      return {
        width: 0,
        height: 0
      };
    const scale = info.scale || 1.0;
    return {
      width: info.width || Math.round((info.logicalWidth || 0) * scale),
      height: info.height || Math.round((info.logicalHeight || 0) * scale)
    };
  }

  function getCleanAppName(appId, fallbackTitle) {
    const name = (appId || "").split(".").pop() || fallbackTitle || "Unknown";
    return name.charAt(0).toUpperCase() + name.slice(1);
  }

  // 合成器能接管启动时优先走 compositor.spawn（继承合成器环境），
  // 未连接/不支持的合成器回退到直接 execDetached。
  function spawn(command) {
    const cmdArray = Array.isArray(command) ? command : (command && typeof command === "object" && command.length !== undefined) ? Array.from(command) : [command];
    if (cmdArray.length === 0)
      return;
    const state = compositorState;
    if (NosdCore.connected && (state.isNiri === true || state.isSway === true)) {
      NosdCore.call("compositor.spawn", {
        command: cmdArray
      }, function (ok, result, error) {
        if (!ok) {
          Logger.w("CompositorUi", "compositor.spawn failed, falling back to execDetached: " + (error || "unknown error"));
          Quickshell.execDetached(cmdArray);
        }
      });
      return;
    }
    Quickshell.execDetached(cmdArray);
  }

  // Split a shell-word-ish string into argv. Unlike trim().split(" "), runs
  // of spaces produce no empty arguments (app2unit  -- → ["app2unit","--"]).
  function _splitArgs(str) {
    return String(str).trim().split(/\s+/).filter(s => s.length > 0);
  }

  // The one launch path for desktop entries (upstream #2435): honours
  // customLaunchPrefix / terminalCommand / runInTerminal, shared by the
  // launcher, the dock and the taskbar.
  function launchDesktopEntry(app) {
    if (!app) {
      Logger.w("CompositorUi", "launchDesktopEntry: no app");
      return;
    }

    Qt.callLater(() => {
                   const execString = (app.exec !== undefined && app.exec !== null) ? String(app.exec) : "";
                   const commandArgs = Array.isArray(app.command) ? app.command : (app.command && app.command.length !== undefined) ? Array.from(app.command) : [];
                   let hasQuotedArgs = execString.includes("\"") || execString.includes("'");
                   let hasSpaceArgs = false;
                   if (!hasQuotedArgs) {
                     hasQuotedArgs = commandArgs.some(arg => {
                                                        const text = String(arg);
                                                        return text.includes("\"") || text.includes("'");
                                                      });
                   }
                   if (!hasSpaceArgs) {
                     hasSpaceArgs = commandArgs.some(arg => String(arg).includes(" "));
                   }
                   if (app.execute && (hasQuotedArgs || hasSpaceArgs)) {
                     Logger.d("CompositorUi", `Detected quoted/space arguments in Exec for ${app.name}, using app.execute()`);
                     app.execute();
                     return;
                   }

                   if (Settings.data.appLauncher.customLaunchPrefixEnabled && Settings.data.appLauncher.customLaunchPrefix.trim() !== "") {
                     // Use custom launch prefix
                     const prefix = _splitArgs(Settings.data.appLauncher.customLaunchPrefix);
                     Logger.d("CompositorUi", `Using custom launch prefix: ${Settings.data.appLauncher.customLaunchPrefix.trim()}`);

                     if (app.runInTerminal && Settings.data.appLauncher.terminalCommand.trim() !== "") {
                       const terminal = _splitArgs(Settings.data.appLauncher.terminalCommand);
                       const command = prefix.concat(terminal.concat(app.command));
                       Logger.d("CompositorUi", `Executing command (with prefix and terminal): ${command.join(" ")}`);
                       Quickshell.execDetached(command);
                     } else {
                       const command = prefix.concat(app.command);
                       Logger.d("CompositorUi", `Executing command (with prefix): ${command.join(" ")}`);
                       Quickshell.execDetached(command);
                     }
                   } else {
                     if (app.runInTerminal && Settings.data.appLauncher.terminalCommand.trim() !== "") {
                       Logger.d("CompositorUi", "Executing terminal app manually: " + app.name);
                       const terminal = _splitArgs(Settings.data.appLauncher.terminalCommand);
                       const command = terminal.concat(app.command);
                       Logger.d("CompositorUi", "Executing command (manual terminal): " + command.join(" "));
                       spawn(command);
                     } else if (app.command && app.command.length > 0) {
                       Logger.d("CompositorUi", "Executing command: " + app.command.join(" "));
                       spawn(app.command);
                     } else if (app.execute) {
                       Logger.d("CompositorUi", "Calling app.execute() for: " + app.name);
                       app.execute();
                     } else {
                       Logger.w("CompositorUi", `Could not launch: ${app.name}. No valid launch method.`);
                     }
                   }
                 });
  }

  // Run a user-configured command line inside the configured terminal
  // (e.g. the taskbar's Task Manager entry). Kept in this service so
  // terminalCommand is only read here — Scripts/dev/check-launch-path.py.
  function launchInTerminal(commandLine) {
    const line = String(commandLine || "").trim();
    if (line === "") {
      Logger.w("CompositorUi", "launchInTerminal: empty command");
      return;
    }
    const terminal = Settings.data.appLauncher.terminalCommand.trim();
    const shell = terminal !== "" ? terminal + " " + line : line;
    Quickshell.execDetached(["sh", "-lc", shell]);
  }
}

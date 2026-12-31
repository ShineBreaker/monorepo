import Nosd.Core 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Window
import Quickshell
import Quickshell.Io
import qs.Commons
import qs.Services.Compositor
import qs.Services.System
import qs.Services.UI
import qs.Widgets

ColumnLayout {
  id: root
  opacity: 0

  onSystemInfoLoadingChanged: {
    if (!systemInfoLoading)
      tabAppearAnim.start();
  }

  NAnim on opacity {
    id: tabAppearAnim
    from: 0
    to: 1
    duration: Style.motionEnter
    curve: "out"
    running: false
  }

  property string currentVersion: Version.currentVersion
  property string commitInfo: ""
  property string qsVersion: ""

  readonly property bool isGitVersion: root.currentVersion.endsWith("-git")
  readonly property int gigaB: (1024 * 1024 * 1024)
  readonly property int gigaD: (1000 * 1000 * 1000)

  // System info properties
  property var systemInfo: null
  property bool systemInfoLoading: true
  property bool systemInfoAvailable: true

  // Combined visibility check: tab must be visible AND the window must be
  // visible (same gate as WifiSubTab/BluetoothSubTab). The stacked DDE layout
  // keeps every sub-tab visible once idle-filled, so `visible` alone is not a
  // "user is looking at this" signal for the host window either.
  readonly property bool effectivelyVisible: root.visible && Window.window && Window.window.visible

  // Version info is a per-session snapshot: spawn fastfetch/qs/git at most
  // once per instance, and only once the page is actually on screen —
  // instantiating the tab (idle fill, keep-alive preload) must not fork
  // subprocesses on its own.
  property bool infoRequested: false

  spacing: 0

  function getModule(type) {
    if (!root.systemInfo)
      return null;
    return root.systemInfo.find(m => m.type === type);
  }

  function getMonitorsText(separator) {
    const sep = separator || "\n";
    const screens = Quickshell.screens || [];
    let lines = [];
    for (let i = 0; i < screens.length; i++) {
      const screen = screens[i];
      const name = screen.name || "Unknown";
      const scaleValue = CompositorUi.getDisplayScale(name);
      lines.push(name + ": " + screen.width + "x" + screen.height + " @ " + scaleValue + "x");
    }
    return lines.join(sep);
  }

  function copyInfoToClipboard() {
    let info = "nosDshell: " + root.currentVersion;
    if (root.isGitVersion && root.commitInfo) {
      info += " (" + root.commitInfo + ")";
    }
    info += "\n";

    if (root.qsVersion) {
      info += "Quickshell: " + root.qsVersion + "\n";
    }

    info += "\nSystem Information\n";
    info += "==================\n";
    if (root.systemInfo) {
      const os = root.getModule("OS");
      const kernel = root.getModule("Kernel");
      const title = root.getModule("Title");
      const product = root.getModule("Host");
      const board = root.getModule("Board");
      const cpu = root.getModule("CPU");
      const gpu = root.getModule("GPU");
      const mem = root.getModule("Memory");
      const wm = root.getModule("WM");
      info += "OS: " + (os?.result?.prettyName || "N/A") + "\n";
      info += "Kernel: " + (kernel?.result?.release || "N/A") + "\n";
      info += "Host: " + (title?.result?.hostName || "N/A") + "\n";
      info += "Product: " + (product?.result?.name || "N/A") + "\n";
      info += "Board: " + (board?.result?.name || "N/A") + "\n";
      info += "CPU: " + (cpu?.result?.cpu || "N/A") + "\n";
      if (gpu?.result && Array.isArray(gpu.result) && gpu.result.length > 0) {
        info += "GPU: " + gpu.result.map(g => g.name || "Unknown").join(", ") + "\n";
      }
      if (mem?.result) {
        info += "Memory: " + (mem.result.total / root.gigaB).toFixed(1) + " GB \n";
      }
      if (wm?.result) {
        info += "WM: " + (wm.result.prettyName || wm.result.processName || "N/A") + "\n";
      }
    }
    const monitors = getMonitorsText("\n").split("\n");
    for (const mon of monitors) {
      info += "Monitor: " + mon + "\n";
    }
    info += "\nSettings\n";
    info += "========\n";
    info += "UI Scale: " + Settings.data.general.scaleRatio + "\n";
    info += "Default Font: " + (Settings.data.ui.fontDefault || "default") + " @ " + Settings.data.ui.fontDefaultScale + "x\n";
    info += "Fixed Font: " + (Settings.data.ui.fontFixed || "default") + " @ " + Settings.data.ui.fontFixedScale + "x\n";
    NosdCore.call("clipboard.copy_text", {
      "text": info
    });
    ToastService.showNotice(I18n.tr("panels.about.title"), I18n.tr("panels.about.info-copied"));
  }

  Component.onCompleted: _startInfoFetch()
  onEffectivelyVisibleChanged: _startInfoFetch()

  function _startInfoFetch() {
    if (!effectivelyVisible || infoRequested)
      return;
    infoRequested = true;

    // Check if fastfetch is available before trying to run it
    checkFastfetchProcess.running = true;
    qsVersionProcess.running = true;

    Logger.d("VersionSubTab", "Current version:", root.currentVersion);
    Logger.d("VersionSubTab", "Is git version:", root.isGitVersion);
    // Only fetch commit info for -git versions
    if (root.isGitVersion) {
      // On NixOS, extract commit hash from the store path first
      if (NosdCore.topic("hardware.host").data.isNixOS === true) {
        var shellDir = Quickshell.shellDir || "";
        Logger.d("VersionSubTab", "Component.onCompleted - NixOS detected, shellDir:", shellDir);
        if (shellDir) {
          // Store path looks like ...-nosdshell-<version>_<commit>/share/nosdshell.
          var match = shellDir.match(/nosdshell-.*_([0-9a-f]{7,})/i);
          if (match && match[1]) {
            // Use first 7 characters of the commit hash
            root.commitInfo = match[1].substring(0, 7);
            Logger.d("VersionSubTab", "Component.onCompleted - Extracted commit from NixOS path:", root.commitInfo);
            return;
          } else {
            Logger.d("VersionSubTab", "Component.onCompleted - Could not extract commit from NixOS path, trying fallback");
          }
        }
      }
      fetchGitCommit();
    }
  }

  function fetchGitCommit() {
    var shellDir = Quickshell.shellDir || "";
    Logger.d("VersionSubTab", "fetchGitCommit - shellDir:", shellDir);
    if (!shellDir) {
      Logger.d("VersionSubTab", "fetchGitCommit - Cannot determine shell directory, skipping git commit fetch");
      return;
    }

    gitProcess.workingDirectory = shellDir;
    gitProcess.running = true;
  }

  // SettingsGroup 1: one DDE SettingsGroup -- rows stack with the
  // 1 px seam of settingsgroup.cpp:46 (DESIGN §3.5.4)
  NSettingsGroup {
    Layout.fillWidth: true
    Process {
      id: gitProcess
      command: ["git", "rev-parse", "--short", "HEAD"]
      running: false

      onExited: function (exitCode) {
        Logger.d("VersionSubTab", "gitProcess - Process exited with code:", exitCode);
        if (exitCode === 0) {
          var gitOutput = stdout.text.trim();
          Logger.d("VersionSubTab", "gitProcess - gitOutput:", gitOutput);
          if (gitOutput) {
            root.commitInfo = gitOutput;
            Logger.d("VersionSubTab", "gitProcess - Set commitInfo to:", root.commitInfo);
          }
        } else {
          Logger.d("VersionSubTab", "gitProcess - Git command failed. Exit code:", exitCode);
        }
      }

      stdout: StdioCollector {}
      stderr: StdioCollector {}
    }

    Process {
      id: qsVersionProcess
      command: ["qs", "--version"]
      running: false

      onExited: function (exitCode) {
        if (exitCode === 0) {
          // Upstream quickshell reports a single line such as
          // "Quickshell 0.3.0 (revision ..., distributed by: ...)"
          var output = stdout.text.trim().split("\n")[0].trim();
          if (output) {
            root.qsVersion = output;
          }
        }
      }

      stdout: StdioCollector {}
      stderr: StdioCollector {}
    }

    // Check if fastfetch is available before attempting to run it
    Process {
      id: checkFastfetchProcess
      command: ["sh", "-c", "command -v fastfetch"]
      running: false

      onExited: function (exitCode) {
        if (exitCode === 0) {
          // fastfetch is available, run it
          Logger.d("VersionSubTab", "fastfetch found, running it");
          fastfetchProcess.running = true;
        } else {
          // fastfetch not found, show error state immediately
          Logger.w("VersionSubTab", "fastfetch not found");
          root.systemInfoLoading = false;
          root.systemInfoAvailable = false;
        }
      }

      stdout: StdioCollector {}
      stderr: StdioCollector {}
    }

    Process {
      id: fastfetchProcess
      command: ["fastfetch", "--format", "json", "--config", Quickshell.shellDir + "/Assets/Services/fastfetch/system-info.jsonc"]
      running: false

      onExited: function (exitCode) {
        root.systemInfoLoading = false;
        if (exitCode === 0) {
          try {
            root.systemInfo = JSON.parse(stdout.text);
            root.systemInfoAvailable = true;
          } catch (e) {
            Logger.w("VersionSubTab", "Failed to parse fastfetch JSON: " + e);
            root.systemInfoAvailable = false;
          }
        } else {
          root.systemInfoAvailable = false;
        }
      }

      stdout: StdioCollector {}
      stderr: StdioCollector {}
    }

    NDccRow {
      plain: true
      interactive: false
      Layout.alignment: Qt.AlignHCenter
      spacing: Style.marginXL

      // nosDshell logo
      Image {
        source: "../../../../../Assets/nosdshell.svg"
        width: 96 * Style.uiScaleRatio
        height: width
        fillMode: Image.PreserveAspectFit
        sourceSize.width: width
        sourceSize.height: height
        mipmap: true
        smooth: true
        Layout.alignment: Qt.AlignBottom
        rotation: Settings.isDebug ? 180 : 0

        Behavior on rotation {
          NAnim {
            duration: Style.animationSlowest
            curve: "out"
          }
        }

        property int debugTapCount: 0

        Timer {
          id: debugTapTimer
          interval: 5000
          onTriggered: parent.debugTapCount = 0
        }

        MouseArea {
          anchors.fill: parent
          onClicked: {
            if (parent.debugTapCount === 0) {
              debugTapTimer.restart();
            }
            parent.debugTapCount++;
            if (parent.debugTapCount >= 8) {
              parent.debugTapCount = 0;
              debugTapTimer.stop();
              Settings.data.debug.enabled = !Settings.data.debug.enabled;
              if (Settings.isDebug) {
                ToastService.showNotice("Debug", I18n.tr("panels.about.debug-enabled"));
              } else {
                ToastService.showNotice("Debug", I18n.tr("panels.about.debug-disabled"));
              }
            }
          }
        }
      }

      ColumnLayout {
        NHeader {
          label: "nosDshell"
        }

        // Versions
        GridLayout {
          columns: 2
          rowSpacing: Style.marginXS
          columnSpacing: Style.marginM

          // Installed Version (Shell)
          NText {
            text: "nosDshell:"
            color: Colors.onShellTertiary
            Layout.alignment: Qt.AlignRight | Qt.AlignVCenter
          }

          RowLayout {
            spacing: Style.marginS

            NText {
              text: root.currentVersion
              color: Colors.onShell
              font.weight: Style.fontWeightSemiBold
            }

            // Git commit in parentheses
            NText {
              id: commitText
              visible: root.isGitVersion
              text: "(" + (root.commitInfo || I18n.tr("common.loading")) + ")"
              color: commitMouseArea.containsMouse ? Colors.accent : Colors.onShellTertiary
              pointSize: Style.fontSizeXS
              font.underline: commitMouseArea.containsMouse && root.commitInfo

              MouseArea {
                id: commitMouseArea
                anchors.fill: parent
                hoverEnabled: true
                cursorShape: root.commitInfo ? Qt.PointingHandCursor : Qt.ArrowCursor
                onEntered: {
                  if (root.commitInfo) {
                    TooltipService.show(commitText, I18n.tr("panels.about.view-commit"));
                  }
                }
                onExited: TooltipService.hide()
                onClicked: {
                  if (root.commitInfo) {
                    Quickshell.execDetached(["xdg-open", "https://github.com/nosDshell/nosd/commit/" + root.commitInfo]);
                  }
                }
              }
            }
          }

          // Quickshell version
          NText {
            visible: root.qsVersion !== ""
            text: "Quickshell:"
            color: Colors.onShellTertiary
            Layout.alignment: Qt.AlignRight | Qt.AlignVCenter
          }

          NText {
            visible: root.qsVersion !== ""
            text: root.qsVersion
            color: Colors.onShell
            font.weight: Style.fontWeightSemiBold
            wrapMode: Text.Wrap
            Layout.fillWidth: true
          }
        }
      }
    }
  }

  // SettingsGroup gap: 15 px between two groups (DESIGN §3.5.4)
  NDccGap {
    Layout.fillWidth: true
  }
  // SettingsGroup 2: one DDE SettingsGroup -- rows stack with the
  // 1 px seam of settingsgroup.cpp:46 (DESIGN §3.5.4)
  NSettingsGroup {
    Layout.fillWidth: true

    NDccRow {
      Layout.fillWidth: true
      clickable: true
      onClicked: root.copyInfoToClipboard()
      NIcon {
        icon: "copy"
        color: Colors.onShell
      }
      NText {
        text: I18n.tr("panels.about.copy-info")
        Layout.fillWidth: true
      }
    }
  }

  // System Information Section

  // SettingsGroup gap: 15 px between two groups (DESIGN §3.5.4)
  NDccGap {
    Layout.fillWidth: true
  }
  // SettingsGroup 3: one DDE SettingsGroup -- rows stack with the
  // 1 px seam of settingsgroup.cpp:46 (DESIGN §3.5.4)
  NSettingsGroup {
    Layout.fillWidth: true

    // Error state (fastfetch not installed) — a status message, rendered as
    // a non-interactive row so it keeps the group's chrome.
    NDccRow {
      visible: !root.systemInfoAvailable
      interactive: false
      Layout.fillWidth: true

      NText {
        text: I18n.tr("panels.about.system-not-installed")
        color: Colors.onShellTertiary
        Layout.fillWidth: true
        Layout.alignment: Qt.AlignVCenter
      }
    }

    // System info grid
    NDccRow {
      plain: true
      interactive: false
      Layout.fillWidth: true

      GridLayout {
        id: sysInfo
        readonly property real textSize: Style.fontSizeS

        visible: root.systemInfoAvailable && root.systemInfo
        Layout.fillWidth: true
        columns: 2
        rowSpacing: Style.marginXS
        columnSpacing: Style.marginM

        // OS
        NText {
          text: I18n.tr("panels.about.system-os")
          color: Colors.onShellTertiary
          pointSize: sysInfo.textSize
        }
        NText {
          text: {
            const os = root.getModule("OS");
            return os?.result?.prettyName || "N/A";
          }
          color: Colors.onShell
          pointSize: sysInfo.textSize
          Layout.fillWidth: true
          wrapMode: Text.Wrap
        }

        // Kernel
        NText {
          text: I18n.tr("panels.about.system-kernel")
          color: Colors.onShellTertiary
          pointSize: sysInfo.textSize
        }
        NText {
          text: {
            const kernel = root.getModule("Kernel");
            return kernel?.result?.release || "N/A";
          }
          color: Colors.onShell
          pointSize: sysInfo.textSize
          Layout.fillWidth: true
          wrapMode: Text.Wrap
        }

        // Host
        NText {
          text: I18n.tr("panels.about.system-host")
          color: Colors.onShellTertiary
          pointSize: sysInfo.textSize
        }
        NText {
          text: {
            const title = root.getModule("Title");
            return title?.result?.hostName || "N/A";
          }
          color: Colors.onShell
          pointSize: sysInfo.textSize
          Layout.fillWidth: true
          wrapMode: Text.Wrap
        }

        // Product name
        NText {
          text: I18n.tr("panels.about.system-product")
          color: Colors.onShellTertiary
          pointSize: sysInfo.textSize
        }
        NText {
          text: {
            const title = root.getModule("Host");
            return title?.result?.name || "N/A";
          }
          color: Colors.onShell
          pointSize: sysInfo.textSize
          Layout.fillWidth: true
          wrapMode: Text.Wrap
        }

        // Board name
        NText {
          text: I18n.tr("panels.about.system-board")
          color: Colors.onShellTertiary
          pointSize: sysInfo.textSize
        }
        NText {
          text: {
            const title = root.getModule("Board");
            return title?.result?.name || "N/A";
          }
          color: Colors.onShell
          pointSize: sysInfo.textSize
          Layout.fillWidth: true
          wrapMode: Text.Wrap
        }

        // Uptime
        NText {
          text: I18n.tr("panels.about.system-uptime")
          color: Colors.onShellTertiary
          pointSize: sysInfo.textSize
        }
        NText {
          text: {
            const value = root.getModule("Uptime")?.result?.uptime;
            return value ? Time.formatVagueHumanReadableDuration(value / 1000) : "-";
          }
          color: Colors.onShell
          pointSize: sysInfo.textSize
          Layout.fillWidth: true
          wrapMode: Text.Wrap
        }

        // CPU
        NText {
          text: I18n.tr("panels.about.system-cpu")
          color: Colors.onShellTertiary
          pointSize: sysInfo.textSize
        }
        NText {
          text: {
            const cpu = root.getModule("CPU");
            if (!cpu?.result)
              return "N/A";
            let cpuText = cpu.result.cpu || "N/A";
            const cores = cpu.result.cores;
            if (cores?.logical) {
              cpuText += " (" + cores.logical + " threads)";
            }
            return cpuText;
          }
          color: Colors.onShell
          pointSize: sysInfo.textSize
          Layout.fillWidth: true
          wrapMode: Text.Wrap
        }

        // GPU
        NText {
          text: I18n.tr("panels.about.system-gpu")
          color: Colors.onShellTertiary
          pointSize: sysInfo.textSize
        }
        NText {
          text: {
            const gpu = root.getModule("GPU");
            if (!gpu?.result || !Array.isArray(gpu.result) || gpu.result.length === 0)
              return "N/A";
            return gpu.result.map(g => g.name || "Unknown").join(", ");
          }
          color: Colors.onShell
          pointSize: sysInfo.textSize
          Layout.fillWidth: true
          wrapMode: Text.Wrap
        }

        // Memory
        NText {
          text: I18n.tr("panels.about.system-memory")
          color: Colors.onShellTertiary
          pointSize: sysInfo.textSize
        }
        NText {
          text: {
            const mem = root.getModule("Memory");
            if (!mem?.result)
              return "N/A";
            const used = (mem.result.used / root.gigaB).toFixed(1);
            const total = (mem.result.total / root.gigaB).toFixed(1);
            return used + " GiB / " + total + " GiB";
          }
          color: Colors.onShell
          pointSize: sysInfo.textSize
          Layout.fillWidth: true
          wrapMode: Text.Wrap
        }

        // Disk
        NText {
          text: I18n.tr("panels.about.system-disk")
          color: Colors.onShellTertiary
          pointSize: sysInfo.textSize
        }
        NText {
          text: {
            const disk = root.getModule("Disk");
            if (!disk?.result || !Array.isArray(disk.result) || disk.result.length === 0)
              return "N/A";
            const rootDisk = disk.result.find(d => d.mountpoint === "/");
            if (!rootDisk?.bytes)
              return "N/A";
            const totalBytes = Number(rootDisk.bytes.total);
            let usedBytes = Number(rootDisk.bytes.used);
            if (!Number.isFinite(usedBytes)) {
              const freeBytes = Number(rootDisk.bytes.free);
              if (Number.isFinite(freeBytes) && Number.isFinite(totalBytes))
                usedBytes = totalBytes - freeBytes;
            }
            if (!Number.isFinite(usedBytes) || !Number.isFinite(totalBytes) || totalBytes <= 0)
              return "N/A";
            const used = (Math.max(0, usedBytes) / root.gigaD).toFixed(1);
            const total = (totalBytes / root.gigaD).toFixed(1);
            return used + " GB / " + total + " GB" + " (" + (rootDisk.filesystem || "unknown") + ")";
          }
          color: Colors.onShell
          pointSize: sysInfo.textSize
          Layout.fillWidth: true
          wrapMode: Text.Wrap
        }

        // WM
        NText {
          text: I18n.tr("panels.about.system-wm")
          color: Colors.onShellTertiary
          pointSize: sysInfo.textSize
        }
        NText {
          text: {
            const wm = root.getModule("WM");
            if (!wm?.result)
              return "N/A";
            let wmText = wm.result.prettyName || wm.result.processName || "N/A";
            if (wm.result.protocolName) {
              wmText += " (" + wm.result.protocolName + ")";
            }
            return wmText;
          }
          color: Colors.onShell
          pointSize: sysInfo.textSize
          Layout.fillWidth: true
          wrapMode: Text.Wrap
        }

        // Packages
        NText {
          text: I18n.tr("panels.about.system-packages")
          color: Colors.onShellTertiary
          pointSize: sysInfo.textSize
        }
        NText {
          text: {
            const pkg = root.getModule("Packages");
            if (!pkg?.result)
              return "N/A";
            const result = pkg.result;
            if (result.all) {
              const managers = [];
              if (result.rpm > 0)
                managers.push("rpm: " + result.rpm);
              if (result.pacman > 0)
                managers.push("pacman: " + result.pacman);
              if (result.dpkg > 0)
                managers.push("dpkg: " + result.dpkg);
              if (result.flatpakSystem > 0 || result.flatpakUser > 0) {
                const flatpak = (result.flatpakSystem || 0) + (result.flatpakUser || 0);
                managers.push("flatpak: " + flatpak);
              }
              if (result.snap > 0)
                managers.push("snap: " + result.snap);
              if (result.nixSystem > 0 || result.nixUser > 0 || result.nixDefault > 0) {
                const nix = (result.nixSystem || 0) + (result.nixUser || 0) + (result.nixDefault || 0);
                managers.push("nix: " + nix);
              }
              if (result.brew > 0)
                managers.push("brew: " + result.brew);
              if (managers.length > 0) {
                return result.all + " (" + managers.join(", ") + ")";
              }
              return result.all.toString();
            }
            return "N/A";
          }
          color: Colors.onShell
          pointSize: sysInfo.textSize
          Layout.fillWidth: true
          wrapMode: Text.Wrap
        }

        // Monitors (2 items per screen: label + value)
        Repeater {
          model: Quickshell.screens.length * 2

          NText {
            readonly property int screenIndex: Math.floor(index / 2)
            readonly property bool isLabel: index % 2 === 0
            readonly property var screen: Quickshell.screens[screenIndex]

            text: {
              if (isLabel)
                return I18n.tr("panels.about.system-monitor");
              const name = screen?.name || "Unknown";
              const scaleValue = CompositorUi.getDisplayScale(name);
              return name + ": " + (screen?.width || 0) + "x" + (screen?.height || 0) + " @ " + scaleValue + "x";
            }
            color: isLabel ? Colors.onShellTertiary : Colors.onShell
            pointSize: sysInfo.textSize
            Layout.fillWidth: !isLabel
            wrapMode: Text.Wrap
          }
        }
      }
    }
  }

  // SettingsGroup gap: 15 px between two groups (DESIGN §3.5.4)
  NDccGap {
    Layout.fillWidth: true
  }
  // Debug group: master switch, module allowlist, minimal logging.
  // Scene forensics live behind `qs ipc call debug …` (DebugService).
  NSettingsGroup {
    title: I18n.tr("panels.about.debug-title")

    Layout.fillWidth: true
    NToggle {
      Layout.fillWidth: true
      label: I18n.tr("panels.about.debug-enabled-label")
      checked: Settings.data.debug.enabled
      defaultValue: Settings.getDefaultValue("debug.enabled")
      onToggled: checked => Settings.data.debug.enabled = checked
    }
    NToggle {
      Layout.fillWidth: true
      label: I18n.tr("panels.about.debug-minimal-label")
      visible: Settings.data.debug.enabled
      checked: Settings.data.debug.logLevel === "warn"
      onToggled: checked => Settings.data.debug.logLevel = checked ? "warn" : "info"
    }
    NTextInput {
      Layout.fillWidth: true
      label: I18n.tr("panels.about.debug-modules-label")
      visible: Settings.data.debug.enabled
      placeholderText: I18n.tr("placeholders.debug-modules")
      text: Settings.data.debug.modules
      onTextChanged: Settings.data.debug.modules = text
    }
  }
}

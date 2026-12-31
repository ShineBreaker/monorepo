/*
* Noctalia – made by https://github.com/noctalia-dev
* Licensed under the MIT License.
* Forks and modifications are allowed under the MIT License,
* but proper credit must be given to the original author.
*/

//@ pragma Env QT_FFMPEG_DECODING_HW_DEVICE_TYPES=vaapi,vdpau
//@ pragma Env QT_FFMPEG_ENCODING_HW_DEVICE_TYPES=vaapi,vdpau

// Qt & Quickshell Core
import Nosd.Core 1.0
import QtQuick
import Quickshell
import Quickshell.Io

// Commons & Services
import qs.Commons

// Modules
import qs.Modules.Background
import qs.Modules.Bar
import qs.Modules.DesktopWidgets
import qs.Modules.Dock
import qs.Modules.Keyring
import qs.Modules.LockScreen
import qs.Modules.MainScreen
import qs.Modules.Notification
import qs.Modules.OSD

import qs.Modules.Panels.Launcher
import qs.Modules.Panels.Settings
import qs.Modules.Polkit
import qs.Modules.Toast
import qs.Modules.Tooltip
import qs.Services.Control
import qs.Services.Hardware
import qs.Services.Keyring
import qs.Services.Location
import qs.Services.Media
import qs.Services.Networking
import qs.Services.Polkit
import qs.Services.Power
import qs.Services.System
import qs.Services.Theming
import qs.Services.UI

ShellRoot {
  id: shellRoot

  // 首次悬停时同步创建，此后复用，随 ShellRoot 而非全局单例销毁。
  Loader {
    active: TooltipService.requested
    sourceComponent: Tooltip {
      Component.onCompleted: TooltipService._instance = this
      onVisibleChanged: {
        if (!visible && TooltipService.activeTooltip === this)
          TooltipService.activeTooltip = null;
      }
    }
  }

  property bool i18nLoaded: false
  property bool settingsLoaded: false
  property bool shellStateLoaded: false

  readonly property bool externalDaemon: Quickshell.env("NOSD_DAEMON_EXTERNAL") === "1"
  readonly property var networkNotifier: NetworkNotifier
  property bool _daemonHandshakeLogged: false
  property int _daemonRestartAttempts: 0
  property bool _daemonExitWarned: false
  property int _coreConnectErrors: 0
  property bool _coreConnectErrorWarned: false
  property bool _powerProfilePrimed: false
  property string _lastPowerProfileName: ""
  property var _batteryNotified: ({})
  // 剪贴板历史上一次成功下发给 daemon 的取值（null = 尚未下发）：只在取值变化、
  // 首次连上或断开重连后重新下发，避免设置加载与重连路径互相重复配置。
  property var _clipboardHistoryApplied: null

  Component.onCompleted: {
    Logger.i("Shell", "---------------------------");
    Logger.i("Shell", "nosDshell Hello!");
  }

  Connections {
    target: Quickshell
    function onReloadCompleted() {
      Quickshell.inhibitReloadPopup();
    }
    function onReloadFailed() {
      if (!Settings?.isDebug) {
        Quickshell.inhibitReloadPopup();
      }
    }
  }

  Connections {
    target: I18n ? I18n : null
    function onTranslationsLoaded() {
      i18nLoaded = true;
    }
  }

  Connections {
    target: Settings ? Settings : null
    function onSettingsLoaded() {
      settingsLoaded = true;
      shellRoot._configureClipboard();
    }
  }

  Connections {
    target: ShellState ? ShellState : null
    function onIsLoadedChanged() {
      if (ShellState.isLoaded) {
        shellStateLoaded = true;
      }
    }
  }

  // Own nosd-daemon for the shell lifetime unless the host asks for an
  // external instance. quickshell-nosd sets PR_SET_PDEATHSIG, so reloads and
  // exits reap the child instead of leaving an orphan behind.
  Process {
    id: daemonProcess
    command: ["nosd-daemon", "daemon"]
    running: !shellRoot.externalDaemon
    environment: ({
      "NOSD_ASSETS_DIR": Quickshell.shellDir + "/Assets",
      "NOSD_SHELL_DIR": Quickshell.shellDir
    })
    stderr: StdioCollector {
      id: daemonStderr
    }
    onExited: function (exitCode, exitStatus) {
      // An external daemon already owns the socket: AddrInUse is expected and
      // NosdCore connects to that daemon instead.
      if (shellRoot.externalDaemon || NosdCore.connected) {
        return;
      }
      if ((exitCode !== 0 || exitStatus !== 0) && !shellRoot._daemonExitWarned) {
        shellRoot._daemonExitWarned = true;
        const detail = String(daemonStderr.text || "").trim();
        Logger.w("NosdCore", "nosd-daemon exited abnormally (code " + exitCode + ", status " + exitStatus + ")" + (detail.length > 0 ? ": " + detail : ""));
      }
      shellRoot._scheduleDaemonRestart();
    }
  }

  Timer {
    id: daemonRestartTimer
    interval: 1000
    repeat: false
    onTriggered: {
      if (shellRoot.externalDaemon || NosdCore.connected) {
        return;
      }
      if (shellRoot._daemonRestartAttempts >= 5) {
        return;
      }
      shellRoot._daemonRestartAttempts++;
      daemonProcess.running = true;
    }
  }

  function _scheduleDaemonRestart() {
    if (shellRoot.externalDaemon || NosdCore.connected) {
      return;
    }
    if (shellRoot._daemonRestartAttempts >= 5) {
      return;
    }
    daemonRestartTimer.restart();
  }

  // Exercises the bridge subscription lifecycle for the shell's lifetime;
  // NosdCore resends the sub after reconnects and releases it on exit.
  NosdSubscription {
    topics: ["compositor.state", "compositor.workspaces", "compositor.windows", "hardware.host", "hardware.battery", "hardware.brightness", "hardware.power_profile", "hardware.inhibit", "hardware.storage", "bluetooth.devices", "wallpaper.state", "wallpaper.list", "theme.state", "imaging", "search.apps"]
    active: true
  }

  Connections {
    target: NosdCore.topic("hardware.power_profile")
    function onRevChanged() {
      Qt.callLater(() => {
        const data = NosdCore.topic("hardware.power_profile").data;
        const name = HardwareUi.powerProfileName(data.activeProfile, data.available);
        if (!shellRoot._powerProfilePrimed) {
          shellRoot._powerProfilePrimed = true;
          shellRoot._lastPowerProfileName = name;
          return;
        }
        if (name === shellRoot._lastPowerProfileName)
          return;
        shellRoot._lastPowerProfileName = name;
        if (name !== "Unknown") {
          ToastService.showNotice(I18n.tr("toast.power-profile.profile-name", {
            "profile": name
          }), I18n.tr("toast.power-profile.changed"), name.toLowerCase().replace(" ", ""));
        }
      });
    }
  }

  Connections {
    target: NosdCore.topic("hardware.battery")
    function onRevChanged() {
      Qt.callLater(() => shellRoot._checkBatteryNotifications());
    }
  }

  Connections {
    target: Settings ? Settings.data.brightness : null
    function onEnableDdcSupportChanged() {
      if (NosdCore.connected) {
        NosdCore.call("hardware.refresh_brightness", {
          "ddc": Settings.data.brightness.enableDdcSupport === true
        });
      }
    }
  }

  function _checkBatteryNotifications() {
    if (Settings.data.notifications.enableBatteryToast !== true)
      return;
    const data = NosdCore.topic("hardware.battery").data;
    if (data.available !== true)
      return;
    const devices = HardwareUi.batteryLaptopDevices(NosdCore.listModel("hardware.battery"));
    const warning = Settings.data.systemMonitor.batteryWarningThreshold;
    const critical = Settings.data.systemMonitor.batteryCriticalThreshold;
    for (let i = 0; i < devices.length; i++) {
      const device = devices[i];
      if (!HardwareUi.isBatteryReady(device))
        continue;
      const key = device.nativePath || device.key || String(i);
      const pct = HardwareUi.batteryPercentage(device);
      const charging = HardwareUi.isBatteryCharging(device);
      const plugged = HardwareUi.isBatteryPluggedIn(device);
      let flags = shellRoot._batteryNotified[key];
      if (!flags) {
        flags = {
          "low": false,
          "critical": false
        };
        shellRoot._batteryNotified[key] = flags;
        // 首个快照只建立基线，与旧服务首次加载不弹通知一致。
        continue;
      }
      if (charging || plugged || pct > warning) {
        flags.low = false;
        flags.critical = false;
        continue;
      }
      if (pct > critical)
        flags.critical = false;
      const level = HardwareUi.isBatteryCritical(device, critical) ? "critical" : (HardwareUi.isBatteryLow(device, warning, critical) ? "low" : "");
      if (!level || flags[level])
        continue;
      flags[level] = true;
      const title = I18n.tr(level === "critical" ? "toast.battery.critical" : "toast.battery.low");
      const desc = I18n.tr(level === "critical" ? "toast.battery.critical-desc" : "toast.battery.low-desc", {
        "percent": pct
      });
      const icon = level === "critical" ? "battery-exclamation" : "battery-charging-2";
      ToastService.showNotice(title, desc, icon, 6000);
    }
  }

  Connections {
    target: NosdCore
    function onConnectedChanged() {
      if (NosdCore.connected) {
        Qt.callLater(shellRoot._handleCoreConnected);
      } else {
        shellRoot._daemonHandshakeLogged = false;
        // daemon 重启后回到“默认不采集”，重连时必须重新下发剪贴板开关。
        shellRoot._clipboardHistoryApplied = null;
      }
      shellRoot._configureClipboard();
    }
    function onLastErrorChanged() {
      if (NosdCore.connected || NosdCore.lastError === "") {
        return;
      }
      shellRoot._coreConnectErrors++;
      if (shellRoot._coreConnectErrorWarned) {
        return;
      }
      // The transport's early attempts race daemon socket creation; keep
      // startup quiet until the daemon has genuinely failed to come up.
      if (shellRoot._coreConnectErrors >= 5) {
        shellRoot._coreConnectErrorWarned = true;
        Logger.w("NosdCore", "Cannot connect to nosd-daemon: " + NosdCore.lastError);
      }
    }
  }

  function _handleCoreConnected() {
    if (!NosdCore.connected || NosdCore.daemonVersion === "" || shellRoot._daemonHandshakeLogged) {
      return;
    }
    shellRoot._daemonHandshakeLogged = true;
    shellRoot._daemonRestartAttempts = 0;
    shellRoot._daemonExitWarned = false;
    shellRoot._coreConnectErrors = 0;
    shellRoot._coreConnectErrorWarned = false;
    Logger.i("NosdCore", "Connected to nosd-daemon " + NosdCore.daemonVersion + " (" + NosdCore.socketPath + ")");
    NosdCore.call("core.ping", {}, function (ok, result, error) {
      if (!ok) {
        Logger.w("NosdCore", "core.ping failed: " + (error || "unknown error"));
        return;
      }
      const info = result || {};
      Logger.i("NosdCore", "core.ping ok: pid=" + info.pid + " version=" + info.version + " proto=" + info.proto);
    });
    if (Settings.data.brightness.enableDdcSupport === true) {
      NosdCore.call("hardware.refresh_brightness", {
        "ddc": true
      });
    }
    shellRoot._configureWeather();
    shellRoot._configureSpectrum();
  }

  // 剪贴板历史由常驻 shell 按设置下发：daemon 默认不采集，打开历史不需要先打开启动器。
  function _configureClipboard() {
    if (!shellRoot.settingsLoaded || !NosdCore.connected)
      return;
    const want = Settings.data.appLauncher.enableClipboardHistory === true;
    if (shellRoot._clipboardHistoryApplied === want)
      return;
    shellRoot._clipboardHistoryApplied = want;
    NosdCore.call("clipboard.configure", {
      "enabled": want
    }, function (ok, _result, error) {
      if (ok)
        return;
      // 下发失败时清掉去重记录，让下一次触发（重连、设置变更）重试。
      if (shellRoot._clipboardHistoryApplied === want)
        shellRoot._clipboardHistoryApplied = null;
      Logger.w("Shell", "clipboard.configure failed: " + (error || "unknown error"));
    });
  }

  Connections {
    target: Settings ? Settings.data.appLauncher : null
    function onEnableClipboardHistoryChanged() {
      shellRoot._configureClipboard();
    }
  }

  function _configureWeather() {
    if (!NosdCore.connected)
      return;
    NosdCore.call("weather.configure", {
      "name": Settings.data.location.name || "",
      "weatherEnabled": Settings.data.location.weatherEnabled === true,
      "autoLocate": Settings.data.location.autoLocate === true,
      "schedulingMode": Settings.data.colorSchemes.schedulingMode || "off"
    });
  }

  function _configureSpectrum() {
    if (!NosdCore.connected)
      return;
    let fps = parseInt(Settings.data.audio.spectrumFrameRate, 10);
    if (!isFinite(fps))
      fps = 30;
    fps = Math.max(1, Math.min(120, fps));
    NosdCore.call("spectrum.configure", {
      "barCount": Settings.data.audio.spectrumMirrored ? 32 : 64,
      "fps": fps
    });
    NosdCore.call("spectrum.set_playback_active", {
      "active": MediaService.isPlaying === true
    });
  }

  Connections {
    target: Settings ? Settings.data.location : null
    function onNameChanged() {
      shellRoot._configureWeather();
    }
    function onWeatherEnabledChanged() {
      shellRoot._configureWeather();
    }
    function onAutoLocateChanged() {
      shellRoot._configureWeather();
    }
  }

  Connections {
    target: Settings ? Settings.data.colorSchemes : null
    function onSchedulingModeChanged() {
      shellRoot._configureWeather();
    }
  }

  Connections {
    target: Settings ? Settings.data.audio : null
    function onSpectrumMirroredChanged() {
      shellRoot._configureSpectrum();
    }
    function onSpectrumFrameRateChanged() {
      shellRoot._configureSpectrum();
    }
  }

  Connections {
    target: MediaService
    function onIsPlayingChanged() {
      if (!NosdCore.connected)
        return;
      NosdCore.call("spectrum.set_playback_active", {
        "active": MediaService.isPlaying === true
      });
    }
  }

  // V4's GC only fires under allocation pressure, but a shell idles at low
  // pressure for days: the JS heap (/memfd:JSGCHeap chunks) accumulates
  // startup and per-poll garbage and never comes back. Collect on a slow
  // cadence so long-running sessions don't creep toward the 1 GB the
  // process peaked at before this timer existed.
  Timer {
    interval: 10 * 60 * 1000
    repeat: true
    running: true
    onTriggered: {
      gc();
      Logger.d("Shell", "Periodic gc() completed");
    }
  }

  Loader {
    active: i18nLoaded && settingsLoaded && shellStateLoaded

    sourceComponent: Item {
      Component.onCompleted: {
        Logger.i("Shell", "---------------------------");

        // Critical services needed for initial UI rendering
        WallpaperUi.init();
        ImagingUi.init();
        AppThemeService.init();
        ColorSchemeService.init();
        DarkModeService.init();

        // Defer non-critical services to unblock first frame
        Qt.callLater(function () {
          NightLightService.apply();
          PolkitService.init();
          KeyringPrompterService.init();
          IdleService.init();
          CustomButtonIPCService.init();
          IPCService.init(screenDetector);

        });

        delayedInitTimer.restart();
      }

      Overview {}
      OverviewTypeToSearch {}
      Background {}
      DesktopWidgets {}
      AllScreens {}
      Dock {}
      Notification {}
      ToastOverlay {}
      OSD {}

      // DDE launcher (DESIGN §3.4): fullscreen layer surface + mini window,
      // opened through LauncherState (taskbar item / IPC / view toggles).
      LauncherFullscreenWindow {}
      LauncherMiniWindow {}

      LockScreen {}
      FadeOverlay {}

      // Polkit auth dialog (DESIGN §3.11): hidden layer surface, shows when
      // PolkitService.isActive flips on an auth request.
      PolkitAuthDialog {}

      // Keyring unlock dialog (DESIGN §3.11): hidden layer surface, shows when
      // KeyringPrompterService.isActive flips on an oo7 unlock request.
      KeyringPromptDialog {}

      // Settings window mode (single window across all monitors).
      // Loader-gated: Migration72 pins ui.settingsPanelMode to controlCenter
      // and the mode picker is gone, so instantiating this window statically
      // would build a second full settings tree (~15.5k lines of tabs) at
      // every startup for nothing. A hand-edited config can still select
      // "window", so keep the escape hatch instead of deleting the window —
      // same rule as SettingsPanel.keepContentAlive.
      Loader {
        active: Settings.data.ui.settingsPanelMode === "window"
        sourceComponent: SettingsPanelWindow {}
      }

      // Shared screen detector for IPC
      CurrentScreenDetector {
        id: screenDetector
      }

      // IPCService is a singleton, initialized via init() in deferred services block
    }
  }

  // Delayed initialization and setup wizard
  Timer {
    id: delayedInitTimer
    running: false
    interval: 1500
    onTriggered: {
      HooksService.init();
      showSetupWizard();
    }
  }

  // Retry timer for when panel isn't ready yet
  Timer {
    id: wizardRetryTimer
    running: false
    interval: 500
    onTriggered: showSetupWizard()
  }

  function showSetupWizard() {
    if (!Settings.shouldOpenSetupWizard) {
      return;
    }

    var targetScreen = PanelService.findScreenForPanels();
    if (!targetScreen) {
      Logger.w("Shell", "No screen available to show wizard");
      return;
    }

    var setupPanel = PanelService.getPanel("setupWizardPanel", targetScreen);
    if (!setupPanel) {
      // Panel not ready, retry
      wizardRetryTimer.restart();
      return;
    }

    setupPanel.open();
  }
}

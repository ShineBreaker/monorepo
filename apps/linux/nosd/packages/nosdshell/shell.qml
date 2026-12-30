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
import qs.Services.Control
import qs.Services.Hardware
import qs.Services.Keyboard
import qs.Services.Keyring
import qs.Services.Location
import qs.Services.Networking
import qs.Services.Plugins
import qs.Services.Polkit
import qs.Services.Power
import qs.Services.System
import qs.Services.Theming
import qs.Services.UI

ShellRoot {
  id: shellRoot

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

  Component.onCompleted: {
    Logger.i("Shell", "---------------------------");
    Logger.i("Shell", "nosDshell Hello!");

    // Initialize plugin system early so Settings can validate plugin widgets
    PluginRegistry.init();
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
    topics: ["core.lifecycle", "compositor.state", "compositor.workspaces", "compositor.windows"]
    active: true
  }

  Connections {
    target: NosdCore
    function onConnectedChanged() {
      if (NosdCore.connected) {
        Qt.callLater(shellRoot._handleCoreConnected);
      } else {
        shellRoot._daemonHandshakeLogged = false;
      }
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
        WallpaperService.init();
        ImageCacheService.init();
        AppThemeService.init();
        ColorSchemeService.init();
        DarkModeService.init();

        // Defer non-critical services to unblock first frame
        Qt.callLater(function () {
          LocationService.init();
          NightLightService.apply();
          PolkitService.init();
          KeyringPrompterService.init();
          IdleInhibitorService.init();
          IdleService.init();
          PowerProfileService.init();
          HostService.init();
          NotificationRulesService.init();
          CustomButtonIPCService.init();
          IPCService.init(screenDetector);

          // Force ClipboardService initialization so clipboard watchers
          // start immediately instead of waiting for first launcher open
          if (Settings.data.appLauncher.enableClipboardHistory) {
            ClipboardService.checkCliphistAvailability();
          }
        });

        delayedInitTimer.restart();
      }

      Overview {}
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

      // Shared screen detector for IPC and plugins
      CurrentScreenDetector {
        id: screenDetector
      }

      // IPCService is a singleton, initialized via init() in deferred services block

      // Container for plugins Main.qml instances (must be in graphics scene)
      Item {
        id: pluginContainer
        visible: false

        Component.onCompleted: {
          PluginService.pluginContainer = pluginContainer;
          PluginService.screenDetector = screenDetector;
        }
      }
    }
  }

  // Delayed initialization and setup wizard
  Timer {
    id: delayedInitTimer
    running: false
    interval: 1500
    onTriggered: {
      HooksService.init();
      FontService.init();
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

pragma Singleton

import Nosd.Core 1.0
import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import Quickshell.Widgets

import qs.Commons
import qs.Modules.Dock
import qs.Modules.Panels.Settings
import qs.Services.Debug
import qs.Services.Hardware
import qs.Services.Location
import qs.Services.Media
import qs.Services.Networking
import qs.Services.Plugins
import qs.Services.Power
import qs.Services.System
import qs.Services.Theming
import qs.Services.UI

Singleton {
  id: root

  readonly property var networkState: NosdCore.topic("network.state").data
  readonly property bool wifiEnabled: root.networkState.wifiEnabled === true
  readonly property bool airplaneModeEnabled: root.networkState.airplaneModeEnabled === true
  readonly property var bluetoothState: NosdCore.topic("bluetooth.state").data
  readonly property bool bluetoothAvailable: root.bluetoothState.available === true
  readonly property bool bluetoothEnabled: root.bluetoothState.enabled === true

  NosdSubscription {
    topics: ["network.state", "bluetooth.state"]
    active: true
  }

  // Screen detector, set via init()
  property var screenDetector: null

  function init(detector) {
    root.screenDetector = detector;
    Logger.i("IPCService", "Service started");
  }

  // Helper for index-based notification lookups in IPC
  function _getNotificationByIndex(index: string, funcName: string) {
    var idx = index === "" ? 0 : parseInt(index);
    if (isNaN(idx)) {
      Logger.w("IPC", "Argument to ipc call '" + funcName + "' must be a number");
      return null;
    }
    if (idx < 0 || idx >= NotificationService.popupModel.count) {
      Logger.w("IPC", "Notification index out of range: " + idx);
      return null;
    }
    return NotificationService.popupModel.get(idx);
  }

  IpcHandler {
    target: "bar"
    function toggle() {
      BarService.toggleVisibility();
    }
    function hideBar() {
      BarService.hide();
    }
    function showBar() {
      BarService.show();
    }
    function peek() {
      BarService.peek();
    }
    function setDisplayMode(mode: string, screen: string) {
      if (mode === "always_visible" || mode === "non_exclusive" || mode === "auto_hide") {
        if (!screen || screen === "all") {
          // Upstream vocabulary lands on the fashion status bar verbatim; the
          // dock strip maps onto keep-showing/keep-hidden — it has no
          // "visible but non-exclusive" mode, so non_exclusive degrades to
          // keep-showing there.
          Settings.data.bar.displayMode = mode;
          if (mode === "non_exclusive") {
            Logger.w("IPC", "non_exclusive has no dock equivalent; the dock keeps reserving space (keep-showing)");
          }
          Settings.data.dock.hideMode = (mode === "auto_hide") ? "keep-hidden" : "keep-showing";
        } else {
          Settings.setScreenOverride(screen, "displayMode", mode);
        }
      }
    }
    function setPosition(position: string, screen: string) {
      var valid = position === "top" || position === "bottom" || position === "left" || position === "right";
      if (!valid) {
        Logger.w("IPC", "Invalid bar position: " + position + ". Valid: top, bottom, left, right");
        return;
      }
      if (!screen || screen === "all") {
        // 任务栏/dock 边——两种模式共用 dock.position；状态栏另走 bar.position
        // （见 Settings.getTaskbarPositionForScreen / getBarPositionForScreen）。
        Settings.data.dock.position = position;
      } else {
        Settings.setScreenOverride(screen, "position", position);
      }
    }
  }

  // Settings IPC helpers (outside IpcHandler to avoid QVariant IPC warnings)
  readonly property var _settingsTabMap: ({
                                            "about": SettingsPanel.Tab.About,
                                            // the 高级 module hosts only Hooks now; Tab.Advanced has no module
                                            "advanced": SettingsPanel.Tab.Hooks,
                                            "audio": SettingsPanel.Tab.Audio,
                                            // bar settings live on the dock tab; Tab.Bar has no module
                                            "bar": SettingsPanel.Tab.Dock,
                                            "colorscheme": SettingsPanel.Tab.ColorScheme,
                                            "lockscreen": SettingsPanel.Tab.LockScreen,
                                            "controlcenter": SettingsPanel.Tab.ControlCenter,
                                            "desktopwidgets": SettingsPanel.Tab.DesktopWidgets,
                                            "osd": SettingsPanel.Tab.OSD,
                                            "display": SettingsPanel.Tab.Display,
                                            "dock": SettingsPanel.Tab.Dock,
                                            "general": SettingsPanel.Tab.General,
                                            "hooks": SettingsPanel.Tab.Hooks,
                                            "launcher": SettingsPanel.Tab.Launcher,
                                            "location": SettingsPanel.Tab.Location,
                                            "connections": SettingsPanel.Tab.Connections,
                                            "notifications": SettingsPanel.Tab.Notifications,
                                            "plugins": SettingsPanel.Tab.Plugins,
                                            "sessionmenu": SettingsPanel.Tab.SessionMenu,
                                            "system": SettingsPanel.Tab.System,
                                            "systemmonitor": SettingsPanel.Tab.System,
                                            "userinterface": SettingsPanel.Tab.UserInterface,
                                            "wallpaper": SettingsPanel.Tab.Wallpaper,
                                            "idle": SettingsPanel.Tab.Idle
                                          })

  function _parseSettingsTabArg(tabArg) {
    var parts = tabArg.split("/");
    var tabId = _resolveSettingsTab(parts[0]);
    var subTabId = parts.length > 1 ? parseInt(parts[1]) : -1;
    return {
      "tab": tabId,
      "subTab": isNaN(subTabId) ? -1 : subTabId
    };
  }

  function _resolveSettingsTab(tabName) {
    if (!tabName)
      return SettingsPanel.Tab.General;
    var key = tabName.toLowerCase().replace(/[-_]/g, "");
    if (key in _settingsTabMap)
      return _settingsTabMap[key];
    Logger.w("IPC", "Unknown settings tab: " + tabName);
    return SettingsPanel.Tab.General;
  }

  function _settingsToggle(tabId, subTabId) {
    root.screenDetector.withCurrentScreen(screen => {
                                            SettingsPanelService.toggle(tabId, subTabId, screen);
                                          });
  }

  function _settingsOpen(tabId, subTabId) {
    root.screenDetector.withCurrentScreen(screen => {
                                            SettingsPanelService.openToTab(tabId, subTabId, screen);
                                          });
  }

  // Helper for the launcher IpcHandler (kept at root scope because functions
  // inside IpcHandler become IPC-callable and can't take a screen object).
  function applyLauncherText(screen, text) {
    var model = LauncherState.modelForScreen(screen);
    if (!model)
      PanelService.openLauncherWithSearch(screen, text);
    else
      model.setSearchText(text);
  }

  IpcHandler {
    target: "settings"

    function toggle() {
      // Bare "settings" opens the all-settings grid (DESIGN §3.5.3)
      root.screenDetector.withCurrentScreen(screen => {
                                              SettingsPanelService.toggleHome(screen);
                                            });
    }

    function toggleTab(tab: string) {
      var parsed = root._parseSettingsTabArg(tab);
      root._settingsToggle(parsed.tab, parsed.subTab);
    }

    function open() {
      root.screenDetector.withCurrentScreen(screen => {
                                              SettingsPanelService.openHome(screen);
                                            });
    }

    function openTab(tab: string) {
      var parsed = root._parseSettingsTabArg(tab);
      root._settingsOpen(parsed.tab, parsed.subTab);
    }
  }

  IpcHandler {
    target: "calendar"
    function toggle() {
      root.screenDetector.withCurrentScreen(screen => {
                                              var clockPanel = PanelService.getPanel("clockPanel", screen);
                                              clockPanel?.toggle(null, "Clock");
                                            });
    }
  }

  IpcHandler {
    target: "notifications"
    function toggleHistory() {
      // DDE: the notifications view is the control center's home page; the
      // toggle flips between it and the all-settings grid (DESIGN §3.5.2).
      root.screenDetector.withCurrentScreen(screen => {
                                              var cc = PanelService.getPanel("controlCenterPanel", screen);
                                              if (!cc)
                                              return;
                                              if (cc.isPanelOpen && !cc.isClosing) {
                                                cc.allSettingsPage = !cc.allSettingsPage;
                                                if (!cc.allSettingsPage)
                                                cc.activeModule = null;
                                              } else {
                                                cc.showNotifications();
                                                cc.open();
                                              }
                                            });
    }
    function toggleDND() {
      NotificationService.doNotDisturb = !NotificationService.doNotDisturb;
    }
    function enableDND() {
      NotificationService.doNotDisturb = true;
    }
    function disableDND() {
      NotificationService.doNotDisturb = false;
    }
    function clear() {
      NotificationService.clearHistory();
    }

    function dismissOldest() {
      NotificationService.dismissOldestPopup();
    }

    function removeOldestHistory() {
      NotificationService.removeOldestHistory();
    }

    function dismissAll() {
      NotificationService.dismissAllPopups();
    }

    function getHistory(): string {
      return JSON.stringify(NotificationService.getHistorySnapshot(), null, 2);
    }

    function removeFromHistory(id: string): bool {
      return NotificationService.removeFromHistory(id);
    }

    function invokeDefault(index: string): bool {
      var notif = root._getNotificationByIndex(index, "notifications invokeDefault");
      if (!notif)
        return false;

      var actions = JSON.parse(notif.actionsJson || "[]");
      if (actions.length === 0)
        return false;

      var actionId = actions.find(a => a.identifier === "default")?.identifier ?? actions[0].identifier;
      return NotificationService.invokeAction(notif.id, actionId);
    }

    function invokeDefaultAndDismiss(index: string): bool {
      var notif = root._getNotificationByIndex(index, "notifications invokeDefaultAndDismiss");
      if (!notif)
        return false;

      var actions = JSON.parse(notif.actionsJson || "[]");
      if (actions.length === 0) {
        NotificationService.dismissPopup(notif.id);
        return false;
      }

      var actionId = actions.find(a => a.identifier === "default")?.identifier ?? actions[0].identifier;
      var result = NotificationService.invokeAction(notif.id, actionId);
      NotificationService.dismissPopup(notif.id);
      return result;
    }

    function invokeAction(id: string, actionId: string): bool {
      if (!id || !actionId) {
        Logger.w("IPC", "Both 'id' and 'actionId' are required for 'notifications invokeAction'");
        return false;
      }
      return NotificationService.invokeAction(id, actionId);
    }

    function getActions(index: string): string {
      var notif = root._getNotificationByIndex(index, "notifications getActions");
      if (!notif)
        return "[]";
      return notif.actionsJson || "[]";
    }
  }

  IpcHandler {
    target: "toast"

    function send(json: string) {
      try {
        var data = JSON.parse(json);
        var title = data.title || "";
        var body = data.body || "";
        var icon = data.icon || "";
        var type = data.type || "notice";
        var duration = data.duration;

        switch (type) {
        case "warning":
          ToastService.showWarning(title, body, duration ?? 4000);
          break;
        case "error":
          ToastService.showError(title, body, duration ?? 6000);
          break;
        default:
          ToastService.showNotice(title, body, icon, duration ?? 3000);
        }
      } catch (error) {
        Logger.e("IPC", "Failed to parse toast JSON: " + error);
      }
    }

    function dismiss() {
      ToastService.dismissToast();
    }
  }

  // Idle Inhibitor / Keep Awake
  IpcHandler {
    target: "idleInhibitor"
    function toggle() {
      KeepAwakeTimer.manualToggle();
    }
    function enable() {
      KeepAwakeTimer.addManualInhibitor(null);
    }
    function disable() {
      KeepAwakeTimer.removeManualInhibitor();
    }
    function enableFor(seconds: string) {
      var secs = parseInt(seconds);
      if (isNaN(secs) || secs <= 0) {
        Logger.w("IPC", "Argument to 'idleInhibitor enableFor' must be a positive number");
        return;
      }
      KeepAwakeTimer.addManualInhibitor(secs);
    }
  }

  IpcHandler {
    target: "launcher"
    function toggle() {
      root.screenDetector.withCurrentScreen(screen => {
                                              var searchText = PanelService.getLauncherSearchText(screen);
                                              var isInAppMode = !searchText.startsWith(">");
                                              if (!PanelService.isLauncherOpen(screen)) {
                                                // Closed -> open in app mode
                                                PanelService.openLauncherWithSearch(screen, "");
                                              } else if (isInAppMode) {
                                                // Already in app mode -> close
                                                PanelService.closeLauncher(screen);
                                              } else {
                                                // In another mode -> switch to app mode
                                                PanelService.setLauncherSearchText(screen, "");
                                              }
                                            });
    }
    function setSearchText(text: string) {
      // Prefer the launcher that is actually open (its screen), otherwise the
      // current screen — the fallback used to target a screen with no launcher,
      // which silently wrote the text into nothing.
      var screen = LauncherState.fullscreenScreen || LauncherState.miniScreen;
      if (!screen) {
        root.screenDetector.withCurrentScreen(s => {
                                                root.applyLauncherText(s, text);
                                              });
        return;
      }
      root.applyLauncherText(screen, text);
    }

    // Cycle Settings.data.appLauncher.displayMode ("free" <-> "category")
    function switchDisplayMode() {
      var mode = Settings.data.appLauncher.displayMode === "category" ? "free" : "category";
      Settings.data.appLauncher.displayMode = mode;
      return mode;
    }
    // Select a DDE category bucket ("all" | "Internet" | ... "Others")
    function selectCategory(category: string) {
      var model = LauncherState.activeModel;
      if (model && model.appsProvider)
        model.appsProvider.selectDDECategory(category);
    }
    // Switch the launcher mode (persisted): "fullscreen" | "mini".
    // LauncherState.setMode swaps the live window when one is open.
    function switchMode(mode: string) {
      LauncherState.setMode(mode);
    }
    function clipboard() {
      root.screenDetector.withCurrentScreen(screen => {
                                              var searchText = PanelService.getLauncherSearchText(screen);
                                              var isInClipMode = searchText.startsWith(">clip");
                                              if (!PanelService.isLauncherOpen(screen)) {
                                                // Closed -> open in clipboard mode
                                                PanelService.openLauncherWithSearch(screen, ">clip ");
                                              } else if (isInClipMode) {
                                                // Already in clipboard mode -> close
                                                PanelService.closeLauncher(screen);
                                              } else {
                                                // In another mode -> switch to clipboard mode
                                                PanelService.setLauncherSearchText(screen, ">clip ");
                                              }
                                            });
    }
    function command() {
      root.screenDetector.withCurrentScreen(screen => {
                                              var searchText = PanelService.getLauncherSearchText(screen);
                                              var isInCmdMode = searchText.startsWith(">cmd");
                                              if (!PanelService.isLauncherOpen(screen)) {
                                                PanelService.openLauncherWithSearch(screen, ">cmd ");
                                              } else if (isInCmdMode) {
                                                PanelService.closeLauncher(screen);
                                              } else {
                                                PanelService.setLauncherSearchText(screen, ">cmd ");
                                              }
                                            });
    }
    function emoji() {
      root.screenDetector.withCurrentScreen(screen => {
                                              var searchText = PanelService.getLauncherSearchText(screen);
                                              var isInEmojiMode = searchText.startsWith(">emoji");
                                              if (!PanelService.isLauncherOpen(screen)) {
                                                // Closed -> open in emoji mode
                                                PanelService.openLauncherWithSearch(screen, ">emoji ");
                                              } else if (isInEmojiMode) {
                                                // Already in emoji mode -> close
                                                PanelService.closeLauncher(screen);
                                              } else {
                                                // In another mode -> switch to emoji mode
                                                PanelService.setLauncherSearchText(screen, ">emoji ");
                                              }
                                            });
    }
    function windows() {
      root.screenDetector.withCurrentScreen(screen => {
                                              var searchText = PanelService.getLauncherSearchText(screen);
                                              var isInWindowsMode = searchText.startsWith(">win");
                                              if (!PanelService.isLauncherOpen(screen)) {
                                                PanelService.openLauncherWithSearch(screen, ">win ");
                                              } else if (isInWindowsMode) {
                                                PanelService.closeLauncher(screen);
                                              } else {
                                                PanelService.setLauncherSearchText(screen, ">win ");
                                              }
                                            });
    }
    function settings() {
      root.screenDetector.withCurrentScreen(screen => {
                                              var searchText = PanelService.getLauncherSearchText(screen);
                                              var isInSettingsMode = searchText.startsWith(">settings");
                                              if (!PanelService.isLauncherOpen(screen)) {
                                                PanelService.openLauncherWithSearch(screen, ">settings ");
                                              } else if (isInSettingsMode) {
                                                PanelService.closeLauncher(screen);
                                              } else {
                                                PanelService.setLauncherSearchText(screen, ">settings ");
                                              }
                                            });
    }
  }

  IpcHandler {
    target: "lockScreen"

    // New preferred method - lock the screen
    function lock() {
      // Only lock if not already locked (prevents the red screen issue)
      if (!PanelService.lockScreen.active) {
        SessionActions.lock();
      }
    }
  }

  function _brightnessTargets() {
    return HardwareUi.brightnessTargets(NosdCore.listModel("hardware.brightness"), NosdCore.topic("hardware.brightness").data, Settings.data.brightness.enableDdcSupport);
  }

  function _cycleProfile(reverse) {
    const data = NosdCore.topic("hardware.power_profile").data;
    if (data.available !== true)
      return;
    const current = data.activeProfile || "";
    const next = HardwareUi.nextPowerProfile(current, reverse);
    if (next !== current) {
      NosdCore.call("hardware.set_power_profile", {
        "profile": next
      });
    }
  }

  IpcHandler {
    target: "brightness"
    function increase() {
      const step = Settings.data.brightness.brightnessStep / 100.0;
      const targets = _brightnessTargets();
      for (let i = 0; i < targets.length; i++) {
        NosdCore.call("hardware.increase_brightness", {
          "step": step,
          "device": targets[i].device
        });
      }
    }
    function decrease() {
      const step = Settings.data.brightness.brightnessStep / 100.0;
      const targets = _brightnessTargets();
      for (let i = 0; i < targets.length; i++) {
        NosdCore.call("hardware.decrease_brightness", {
          "step": step,
          "device": targets[i].device
        });
      }
    }
    function set(value: string) {
      var val = parseFloat(value);
      if (isNaN(val))
        return;

      // Normalize logic: heuristic handling of 0-100 vs 0-1
      if (val > 1.0)
        val = val / 100.0;

      // Clamp
      val = Math.max(0.0, Math.min(1.0, val));

      const targets = _brightnessTargets();
      for (let i = 0; i < targets.length; i++) {
        NosdCore.call("hardware.set_brightness", {
          "value": val,
          "device": targets[i].device
        });
      }
    }
  }

  IpcHandler {
    target: "monitors"
    function on() {
      NosdCore.call("compositor.power_on_monitors", {});
    }
    function off() {
      NosdCore.call("compositor.power_off_monitors", {});
    }
  }

  IpcHandler {
    target: "darkMode"
    function toggle() {
      Settings.data.colorSchemes.darkMode = !Settings.data.colorSchemes.darkMode;
    }
    function setDark() {
      Settings.data.colorSchemes.darkMode = true;
    }
    function setLight() {
      Settings.data.colorSchemes.darkMode = false;
    }
  }

  IpcHandler {
    target: "nightLight"
    function toggle() {
      if (!ProgramCheckerService.wlsunsetAvailable) {
        Logger.w("IPC", "wlsunset not available, cannot toggle night light");
        return;
      }

      if (Settings.data.nightLight.forced) {
        Settings.data.nightLight.forced = false;
      } else {
        if (Settings.data.nightLight.enabled) {
          Settings.data.nightLight.enabled = false;
        } else {
          Settings.data.nightLight.forced = true;
          Settings.data.nightLight.enabled = true;
        }
      }
    }
  }

  IpcHandler {
    target: "colorScheme"
    function set(schemeName: string) {
      ColorSchemeService.setPredefinedScheme(schemeName);
    }
    function setGenerationMethod(method: string) {
      var valid = false;
      for (var i = 0; i < TemplateProcessor.schemeTypes.length; i++) {
        if (TemplateProcessor.schemeTypes[i].key === method) {
          valid = true;
          break;
        }
      }

      if (valid) {
        Settings.data.colorSchemes.generationMethod = method;
      } else {
        Logger.w("IPC", "Invalid generation method received: " + method);
      }
    }
  }

  IpcHandler {
    target: "volume"
    function increase() {
      AudioService.increaseVolume();
    }
    function decrease() {
      AudioService.decreaseVolume();
    }
    function muteOutput() {
      AudioService.setOutputMuted(!AudioService.muted);
    }
    function increaseInput() {
      AudioService.increaseInputVolume();
    }
    function decreaseInput() {
      AudioService.decreaseInputVolume();
    }
    function muteInput() {
      AudioService.setInputMuted(!AudioService.inputMuted);
    }
    function togglePanel() {
      root.screenDetector.withCurrentScreen(screen => {
                                              var panel = PanelService.getPanel("audioPanel", screen);
                                              panel?.toggle(null, "Volume");
                                            });
    }
    function openPanel() {
      root.screenDetector.withCurrentScreen(screen => {
                                              var panel = PanelService.getPanel("audioPanel", screen);
                                              panel?.open(null, "Volume");
                                            });
    }
    function closePanel() {
      root.screenDetector.withCurrentScreen(screen => {
                                              var panel = PanelService.getPanel("audioPanel", screen);
                                              panel?.close(null, "Volume");
                                            });
    }
  }

  IpcHandler {
    target: "sessionMenu"
    function toggle() {
      root.screenDetector.withCurrentScreen(screen => {
                                              var sessionMenuPanel = PanelService.getPanel("sessionMenuPanel", screen);
                                              // Session Menu is never open near the bar
                                              sessionMenuPanel?.toggle();
                                            });
    }

    function lock() {
      if (!PanelService.lockScreen.active) {
        SessionActions.lock();
      }
    }

    function lockAndSuspend() {
      // Only lock and suspend if not already locked
      if (!PanelService.lockScreen.active) {
        SessionActions.lockAndSuspend();
      }
    }
  }

  IpcHandler {
    target: "controlCenter"
    function toggle() {
      root.screenDetector.withCurrentScreen(screen => {
                                              var controlCenterPanel = PanelService.getPanel("controlCenterPanel", screen);
                                              controlCenterPanel?.toggle();
                                            });
    }

    function open() {
      root.screenDetector.withCurrentScreen(screen => {
                                              var controlCenterPanel = PanelService.getPanel("controlCenterPanel", screen);
                                              controlCenterPanel?.open();
                                            });
    }

    function notifications() {
      root.screenDetector.withCurrentScreen(screen => {
                                              var controlCenterPanel = PanelService.getPanel("controlCenterPanel", screen);
                                              if (!controlCenterPanel)
                                              return;
                                              controlCenterPanel.showNotifications();
                                              if (!controlCenterPanel.isPanelOpen || controlCenterPanel.isClosing)
                                              controlCenterPanel.open();
                                            });
    }

    // Select a quick-control page: cards | basic | wifi | bluetooth | display | vpn
    function quickPage(page: string) {
      root.screenDetector.withCurrentScreen(screen => {
                                              var controlCenterPanel = PanelService.getPanel("controlCenterPanel", screen);
                                              if (!controlCenterPanel)
                                              return;
                                              controlCenterPanel.pendingQuickPage = page;
                                              if (!controlCenterPanel.isPanelOpen || controlCenterPanel.isClosing)
                                              controlCenterPanel.open();
                                            });
    }
  }

  IpcHandler {
    target: "dock"
    function toggle() {
      Settings.data.dock.enabled = !Settings.data.dock.enabled;
    }

    // Open the light dock settings menu centered on the dock's screen edge.
    // Used for verification screenshots and scripted menu checks.
    function showSettingsMenu() {
      root.screenDetector.withCurrentScreen(screen => {
                                              DockSettingsMenu.openAtDockCenter(screen);
                                            });
    }

    // Open the settings menu and expand its first submenu (verification).
    function showSettingsSubmenu() {
      root.screenDetector.withCurrentScreen(screen => {
                                              DockSettingsMenu.openSubmenuPreview(screen);
                                            });
    }
  }

  // Wallpaper IPC: trigger a new random wallpaper
  IpcHandler {
    target: "wallpaper"
    function toggle() {
      if (Settings.data.wallpaper.enabled) {
        root.screenDetector.withCurrentScreen(screen => {
                                                var wallpaperPanel = PanelService.getPanel("wallpaperPanel", screen);
                                                wallpaperPanel?.toggle();
                                              });
      }
    }

    function random(screen: string) {
      if (Settings.data.wallpaper.enabled) {
        if (!screen || screen === "all" || screen.trim().length === 0) {
          screen = undefined;
        }
        WallpaperService.setRandomWallpaper(screen);
      }
    }

    function get(screen: string): string {
      if (screen === "all" || screen === "") {
        if (Quickshell.screens.length > 1) {
          return JSON.stringify(WallpaperService.getWallpapersEffectiveMap());
        }
        return WallpaperService.getWallpaper(Quickshell.screens[0].name) ?? "";
      } else {
        var found = Quickshell.screens.find(s => s.name === screen);
        if (!found) {
          Logger.w("IPC", "wallpaper get: unknown screen: " + screen);
          return "";
        }
        return WallpaperService.getWallpaper(screen) ?? "";
      }
    }

    function set(path: string, screen: string) {
      if (screen === "all" || screen === "") {
        screen = undefined;
      }
      WallpaperService.changeWallpaper(path, screen);
    }

    function refresh() {
      WallpaperService.refreshWallpapersList();
    }

    function toggleAutomation() {
      Settings.data.wallpaper.automationEnabled = !Settings.data.wallpaper.automationEnabled;
    }
    function disableAutomation() {
      Settings.data.wallpaper.automationEnabled = false;
    }
    function enableAutomation() {
      Settings.data.wallpaper.automationEnabled = true;
    }
  }

  IpcHandler {
    target: "wifi"
    function toggle() {
      NosdCore.call("network.set_wifi_enabled", {
        enabled: !root.wifiEnabled
      });
    }
    function enable() {
      NosdCore.call("network.set_wifi_enabled", {
        enabled: true
      });
    }
    function disable() {
      NosdCore.call("network.set_wifi_enabled", {
        enabled: false
      });
    }
  }

  IpcHandler {
    target: "network"
    function togglePanel() {
      root.screenDetector.withCurrentScreen(screen => {
                                              var networkPanel = PanelService.getPanel("networkPanel", screen);
                                              networkPanel?.toggle(null, "Network");
                                            });
    }
  }

  IpcHandler {
    target: "bluetooth"
    function toggle() {
      if (!root.bluetoothAvailable)
        return;
      if (!root.bluetoothEnabled && root.airplaneModeEnabled)
        return;
      NosdCore.call("bluetooth.set_enabled", {
        enabled: !root.bluetoothEnabled
      });
    }
    function enable() {
      if (!root.bluetoothAvailable || root.airplaneModeEnabled)
        return;
      NosdCore.call("bluetooth.set_enabled", {
        enabled: true
      });
    }
    function disable() {
      if (!root.bluetoothAvailable)
        return;
      NosdCore.call("bluetooth.set_enabled", {
        enabled: false
      });
    }
    function togglePanel() {
      root.screenDetector.withCurrentScreen(screen => {
                                              var bluetoothPanel = PanelService.getPanel("bluetoothPanel", screen);
                                              bluetoothPanel?.toggle(null, "Bluetooth");
                                            });
    }
    function toggleAutoConnect() {
      Settings.data.network.bluetoothAutoConnect = !Settings.data.network.bluetoothAutoConnect;
    }
    function enableAutoConnect() {
      Settings.data.network.bluetoothAutoConnect = true;
    }
    function disableAutoConnect() {
      Settings.data.network.bluetoothAutoConnect = false;
    }
  }

  IpcHandler {
    target: "airplaneMode"
    function toggle() {
      NosdCore.call("network.set_airplane_mode", {
        enabled: !root.airplaneModeEnabled
      });
    }
    function enable() {
      NosdCore.call("network.set_airplane_mode", {
        enabled: true
      });
    }
    function disable() {
      NosdCore.call("network.set_airplane_mode", {
        enabled: false
      });
    }
  }

  IpcHandler {
    target: "battery"
    function togglePanel() {
      root.screenDetector.withCurrentScreen(screen => {
                                              var batteryPanel = PanelService.getPanel("batteryPanel", screen);
                                              batteryPanel?.toggle(null, "Battery");
                                            });
    }
  }

  IpcHandler {
    target: "powerProfile"
    function cycle() {
      _cycleProfile(false);
    }

    function cycleReverse() {
      _cycleProfile(true);
    }

    function set(mode: string) {
      let profile = "";
      switch (mode) {
      case "performance":
        profile = "performance";
        break;
      case "balanced":
        profile = "balanced";
        break;
      case "powersaver":
        profile = "power-saver";
        break;
      }
      if (profile !== "") {
        NosdCore.call("hardware.set_power_profile", {
          "profile": profile
        });
      }
    }

    function togglePerformanceMode() {
      PerformanceModeState.togglePerformanceMode();
    }

    function enablePerformanceMode() {
      PerformanceModeState.setPerformanceMode(true);
    }

    function disablePerformanceMode() {
      PerformanceModeState.setPerformanceMode(false);
    }
  }

  IpcHandler {
    target: "media"

    function toggle() {
      root.screenDetector.withCurrentScreen(screen => {
                                              var panel = PanelService.getPanel("mediaPlayerPanel", screen);
                                              panel?.toggle(null, "MediaMini");
                                            });
    }

    function playPause() {
      MediaService.playPause();
    }

    function play() {
      MediaService.play();
    }

    function stop() {
      MediaService.stop();
    }

    function pause() {
      MediaService.pause();
    }

    function next() {
      MediaService.next();
    }

    function previous() {
      MediaService.previous();
    }

    function seekRelative(offset: string) {
      var offsetVal = parseFloat(offset);
      if (Number.isNaN(offsetVal)) {
        Logger.w("Media", "Argument to ipc call 'media seekRelative' must be a number");
        return;
      }
      MediaService.seekRelative(offsetVal);
    }

    function seekByRatio(position: string) {
      var positionVal = parseFloat(position);
      if (Number.isNaN(positionVal)) {
        Logger.w("Media", "Argument to ipc call 'media seekByRatio' must be a number");
        return;
      }
      MediaService.seekByRatio(positionVal);
    }
  }

  IpcHandler {
    target: "state"

    // Returns all settings and shell state as JSON
    function all(): string {
      try {
        var snapshot = ShellState.buildStateSnapshot();
        if (!snapshot) {
          throw new Error("State snapshot unavailable");
        }
        return JSON.stringify(snapshot, null, 2);
      } catch (error) {
        Logger.e("IPC", "Failed to serialize state:", error);
        return JSON.stringify({
                                "error": "Failed to serialize state: " + error
                              }, null, 2);
      }
    }
  }

  IpcHandler {
    target: "desktopWidgets"
    function toggle() {
      Settings.data.desktopWidgets.enabled = !Settings.data.desktopWidgets.enabled;
    }
    function disable() {
      Settings.data.desktopWidgets.enabled = false;
    }
    function enable() {
      Settings.data.desktopWidgets.enabled = true;
    }
    function edit() {
      DesktopWidgetRegistry.editMode = !DesktopWidgetRegistry.editMode;
    }
  }

  IpcHandler {
    target: "location"
    function get(): string {
      return Settings.data.location.name;
    }
    function set(name: string) {
      Settings.data.location.name = name;
      LocationService.update();
    }
  }

  IpcHandler {
    target: "systemMonitor"
    function toggle() {
      root.screenDetector.withCurrentScreen(screen => {
                                              var panel = PanelService.getPanel("systemStatsPanel", screen);
                                              panel?.toggle(null, "SystemMonitor");
                                            });
    }
  }

  IpcHandler {
    target: "plugin"
    function openSettings(key: string) {
      var manifest = PluginRegistry.getPluginManifest(key);
      if (!manifest) {
        Logger.w("IPC", "Plugin not found:", key);
        return;
      }
      if (!manifest.entryPoints?.settings) {
        Logger.w("IPC", "Plugin has no settings entry point:", key);
        return;
      }
      root.screenDetector.withCurrentScreen(screen => {
                                              BarService.openPluginSettings(screen, manifest);
                                            });
    }

    function openPanel(key: string) {
      var manifest = PluginRegistry.getPluginManifest(key);
      if (!manifest) {
        Logger.w("IPC", "Plugin not found:", key);
        return;
      }
      if (!manifest.entryPoints?.panel) {
        Logger.w("IPC", "Plugin has no panel entry point:", key);
        return;
      }
      root.screenDetector.withCurrentScreen(screen => {
                                              PluginService.openPluginPanel(key, screen, null);
                                            });
    }

    function closePanel(key: string) {
      var manifest = PluginRegistry.getPluginManifest(key);
      if (!manifest) {
        Logger.w("IPC", "Plugin not found:", key);
        return;
      }
      if (!manifest.entryPoints?.panel) {
        Logger.w("IPC", "Plugin has no panel entry point:", key);
        return;
      }
      root.screenDetector.withCurrentScreen(screen => {
                                              var api = PluginService.getPluginAPI(key);
                                              if (api) {
                                                api.closePanel(screen);
                                              }
                                            });
    }

    function togglePanel(key: string) {
      var manifest = PluginRegistry.getPluginManifest(key);
      if (!manifest) {
        Logger.w("IPC", "Plugin not found:", key);
        return;
      }
      if (!manifest.entryPoints?.panel) {
        Logger.w("IPC", "Plugin has no panel entry point:", key);
        return;
      }
      root.screenDetector.withCurrentScreen(screen => {
                                              PluginService.togglePluginPanel(key, screen, null);
                                            });
    }
  }

  IpcHandler {
    target: "debug"

    function toggle() {
      Settings.data.debug.enabled = !Settings.data.debug.enabled;
      Logger.i("Debug", "debug.enabled=" + Settings.data.debug.enabled);
    }

    function enable() {
      Settings.data.debug.enabled = true;
    }

    function disable() {
      Settings.data.debug.enabled = false;
    }

    function setModules(modules: string) {
      Settings.data.debug.modules = modules;
    }

    function setLogLevel(level: string) {
      if (level === "info" || level === "warn") {
        Settings.data.debug.logLevel = level;
      } else {
        Logger.w("Debug", "unknown logLevel '" + level + "' (info|warn)");
      }
    }

    function status(): string {
      return DebugService.statusText();
    }

    function list(): string {
      return DebugService.rootNames();
    }

    function tree(name: string, depth: int): string {
      return DebugService.dumpRegisteredRoot(name, depth);
    }

    function watch(name: string): string {
      return DebugService.watchTree(name);
    }

    function unwatch(name: string): string {
      DebugService.unwatchTree(name);
      return "unwatched " + name;
    }

    function dump(): string {
      return DebugService.dumpAllRoots();
    }

    function opened(depth: int): string {
      return DebugService.dumpOpenedPanel(depth);
    }

    // PanelService → slot → PanelBackground render-chain snapshot: opened/closing
    // panel, slot assignments, screen match, panelRegion geometry, and every
    // MainScreen root's isPanelOpen/color in one call.
    function backgroundChain(): string {
      return DebugService.dumpBackgroundChain();
    }

    // ObjectName lookup: walks the full subtree (no depth cap) and returns
    // describe() — type, WxH and the window-local scene position — so verify
    // scenes can locate items without probing coordinates. A trailing
    // " G@x,y" adds mapToGlobal(): identical to the local position on layer
    // surfaces (Qt reports them at 0,0) and parent-surface-relative inside
    // anchored PopupWindows — callers add the host window's screen offset
    // (see DEBUGGING.md).
    function find(root: string, objectName: string): string {
      var it = DebugService.findItem(root, objectName);
      if (!it)
        return "no item '" + objectName + "' under " + root + " (roots: " + DebugService.rootNames() + ")";
      return DebugService.describeGlobal(it);
    }

    // Every match, one describe() line each (hidden ones flagged "hidden").
    function findAll(root: string, objectName: string): string {
      var items = DebugService.findAllItems(root, objectName);
      if (items.length === 0)
        return "no item '" + objectName + "' under " + root + " (roots: " + DebugService.rootNames() + ")";
      return items.map(it => DebugService.describeGlobal(it)).join("\n");
    }

    // Read a property off an item: find(root, objectName).prop — e.g.
    // "debug get cc-eDP-1 contentLoader status" → "1" (Ready).
    // Supports dot-separated paths: "ownAlphaSlot0.assignedPanel.objectName".
    function get(root: string, objectName: string, prop: string): string {
      var it = objectName === "" ? DebugService.rootItem(root) : DebugService.findItem(root, objectName);
      if (!it)
        return "no item '" + objectName + "' under " + root;
      try {
        var parts = prop.split(".");
        var v = it;
        for (var i = 0; i < parts.length; i++) {
          if (v === null || v === undefined)
            return "null";
          v = v[parts[i]];
        }
        return String(v);
      } catch (e) {
        return "error: " + e;
      }
    }

    function hit(root: string, x: real, y: real): string {
      // 40: settings rows sit ~25 levels under the cc-frame root (panel →
      // module view → scroll → tab stack → group), past the old 24-level cap.
      return DebugService.hitTest(root, x, y, 40);
    }

    // Show the shared tooltip anchored on a debug-visible item ("" = the
    // root itself). Hover can't be injected where no virtual-pointer
    // protocol exists — e.g. nested niri — so this is the scripted way to
    // open a tooltip for compositor-level checks (popup blur regions).
    function tip(root: string, objectName: string, text: string): string {
      var it = objectName === "" ? DebugService.rootItem(root) : DebugService.findItem(root, objectName);
      if (!it)
        return "no item '" + objectName + "' under " + root;
      TooltipService.show(it, text, "auto", 0);
      return "shown";
    }

    function set(root: string, objectName: string, prop: string, value: string): string {
      return DebugService.setProperty(root, objectName, prop, value);
    }
  }
}

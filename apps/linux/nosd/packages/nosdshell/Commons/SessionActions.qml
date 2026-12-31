pragma Singleton

import Nosd.Core 1.0
import QtQuick
import Quickshell
import qs.Commons
import qs.Services.Control
import qs.Services.UI

// Single dispatch point for session/power actions. This switch used to live
// inline in both ShutdownActions.execute (Modules/Panels/SessionMenu) and the
// launcher's session search results (Modules/Panels/Launcher/Providers/
// SessionProvider), and the two copies had already drifted apart on "lock".
// Routing every entry point through root.lock() (custom command first,
// lockScreen fallback) makes all surfaces behave identically. Power actions
// honour custom commands / HooksService here, then dispatch the default
// action to the daemon's compositor.* RPCs.
//
// Being an engine-wide singleton, this object outlives panel unloading, so it
// is safe to call from Qt.callLater closures fired after launcher.close()
// unloads the panel (see 072eb6d05).
Singleton {
  id: root

  function getCustomCommand(action) {
    const powerOptions = Settings.data.sessionMenu.powerOptions || [];
    for (let i = 0; i < powerOptions.length; i++) {
      const option = powerOptions[i];
      if (option.action === action && option.enabled && option.command && option.command.trim() !== "") {
        return option.command.trim();
      }
    }
    return "";
  }

  function executeSessionAction(action) {
    const customCommand = getCustomCommand(action);
    if (customCommand) {
      Logger.i("SessionActions", `Executing custom command for action: ${action} Command: ${customCommand}`);
      Quickshell.execDetached(["sh", "-c", customCommand]);
      return true;
    }
    return false;
  }

  function logout() {
    Logger.i("SessionActions", "Logout requested");
    if (executeSessionAction("logout"))
      return;
    NosdCore.call("compositor.logout", {});
  }

  function shutdown() {
    Logger.i("SessionActions", "Shutdown requested");
    if (executeSessionAction("shutdown"))
      return;
    HooksService.executeSessionHook("shutdown", () => {
                                      NosdCore.call("compositor.shutdown", {});
                                    });
  }

  function reboot() {
    Logger.i("SessionActions", "Reboot requested");
    if (executeSessionAction("reboot"))
      return;
    HooksService.executeSessionHook("reboot", () => {
                                      NosdCore.call("compositor.reboot", {});
                                    });
  }

  function userspaceReboot() {
    Logger.i("SessionActions", "Userspace reboot requested");
    if (executeSessionAction("userspaceReboot"))
      return;
    HooksService.executeSessionHook("userspaceReboot", () => {
                                      NosdCore.call("compositor.userspace_reboot", {});
                                    });
  }

  function rebootToUefi() {
    Logger.i("SessionActions", "Reboot to UEFI firmware requested");
    if (executeSessionAction("rebootToUefi"))
      return;
    HooksService.executeSessionHook("rebootToUefi", () => {
                                      NosdCore.call("compositor.reboot_to_uefi", {});
                                    });
  }

  function suspend() {
    Logger.i("SessionActions", "Suspend requested");
    if (executeSessionAction("suspend"))
      return;
    NosdCore.call("compositor.suspend", {});
  }

  function lock() {
    Logger.i("SessionActions", "LockScreen requested");
    if (executeSessionAction("lock"))
      return;
    if (PanelService && PanelService.lockScreen) {
      PanelService.lockScreen.active = true;
    }
  }

  function hibernate() {
    Logger.i("SessionActions", "Hibernate requested");
    if (executeSessionAction("hibernate"))
      return;
    NosdCore.call("compositor.hibernate", {});
  }

  property int lockAndSuspendCheckCount: 0

  function lockAndSuspend() {
    Logger.i("SessionActions", "Lock and suspend requested");

    // if a custom lock command exists, execute it and suspend without wait
    if (executeSessionAction("lock")) {
      suspend();
      return;
    }

    // If already locked, suspend immediately
    if (PanelService && PanelService.lockScreen && PanelService.lockScreen.active) {
      Logger.i("SessionActions", "Screen already locked, suspending");
      suspend();
      return;
    }

    // Lock the screen first
    try {
      if (PanelService && PanelService.lockScreen) {
        PanelService.lockScreen.active = true;
        lockAndSuspendCheckCount = 0;

        // Wait for lock screen to be confirmed active before suspending
        lockAndSuspendTimer.start();
      } else {
        Logger.w("SessionActions", "Lock screen not available, suspending without lock");
        suspend();
      }
    } catch (e) {
      Logger.w("SessionActions", "Failed to activate lock screen before suspend: " + e);
      suspend();
    }
  }

  Timer {
    id: lockAndSuspendTimer
    interval: 100
    repeat: true
    running: false

    onTriggered: {
      root.lockAndSuspendCheckCount++;

      // Check if lock screen is now active
      if (PanelService && PanelService.lockScreen && PanelService.lockScreen.active) {
        // Verify the lock screen component is loaded
        if (PanelService.lockScreen.item) {
          Logger.i("SessionActions", "Lock screen confirmed active, suspending");
          stop();
          root.lockAndSuspendCheckCount = 0;
          root.suspend();
        } else {
          // Lock screen is active but component not loaded yet, wait a bit more
          if (root.lockAndSuspendCheckCount > 20) {
            // Max 2 seconds wait
            Logger.w("SessionActions", "Lock screen active but component not loaded, suspending anyway");
            stop();
            root.lockAndSuspendCheckCount = 0;
            root.suspend();
          }
        }
      } else {
        // Lock screen not active yet, keep checking
        if (root.lockAndSuspendCheckCount > 30) {
          // Max 3 seconds wait
          Logger.w("SessionActions", "Lock screen failed to activate, suspending anyway");
          stop();
          root.lockAndSuspendCheckCount = 0;
          root.suspend();
        }
      }
    }
  }

  function execute(action) {
    switch (action) {
    case "lock":
      root.lock();
      break;
    case "suspend":
      if (Settings.data.general.lockOnSuspend) {
        root.lockAndSuspend();
      } else {
        root.suspend();
      }
      break;
    case "hibernate":
      root.hibernate();
      break;
    case "reboot":
      root.reboot();
      break;
    case "userspaceReboot":
      root.userspaceReboot();
      break;
    case "rebootToUefi":
      root.rebootToUefi();
      break;
    case "logout":
      root.logout();
      break;
    case "shutdown":
      root.shutdown();
      break;
    }
  }
}

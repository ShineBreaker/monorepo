import Nosd.Core 1.0
import QtQuick
import Quickshell
import qs.Commons

Item {
  id: root

  property string name: I18n.tr("common.windows")
  property var launcher: null
  property bool handleSearch: Settings.data.appLauncher.enableWindowsSearch
  property string supportedLayouts: "list"
  property string iconMode: Settings.data.appLauncher.iconMode

  function init() {
    Logger.d("WindowsProvider", "Initialized");
  }

  // Check if this provider handles the command
  function handleCommand(searchText) {
    return searchText.startsWith(">win");
  }

  // Return available commands when user types ">"
  function commands() {
    return [
          {
            "name": ">win",
            "description": I18n.tr("launcher.providers.windows-search-description"),
            "icon": iconMode === "tabler" ? "app-window" : "preferences-system-windows",
            "isTablerIcon": true,
            "isImage": false,
            "onActivate": function () {
              launcher.setSearchText(">win ");
            }
          }
        ];
  }

  function _matchScore(text, needle) {
    const lower = String(text || "").toLowerCase();
    if (lower === needle)
      return 100;
    const idx = lower.indexOf(needle);
    if (idx === 0)
      return 90;
    if (idx > 0)
      return 70 - Math.min(idx, 20);
    let pos = 0;
    for (let i = 0; i < needle.length; i++) {
      const found = lower.indexOf(needle[i], pos);
      if (found < 0)
        return -1;
      pos = found + 1;
    }
    return 30;
  }

  function getResults(query) {
    if (!query)
      return [];

    var trimmed = query.trim();

    // Handle command mode: ">win" or ">win <search>"
    var isCommandMode = trimmed.startsWith(">win");
    if (isCommandMode) {
      // Extract search term after ">win "
      var searchTerm = trimmed.substring(4).trim();
      // In command mode, show all windows if no search term
      if (searchTerm.length === 0) {
        return getAllWindows();
      }
      trimmed = searchTerm;
    } else {
      // Regular search mode - require at least 2 chars
      if (trimmed.length < 2)
        return [];
    }

    var items = [];

    // Collect all windows from compositor.windows
    const windowsModel = NosdCore.listModel("compositor.windows");
    const needle = trimmed.toLowerCase();
    let matches = [];
    for (var i = 0; i < windowsModel.count; i++) {
      var win = windowsModel.get(i);
      var title = win.title || "";
      var appId = win.appId || "";
      var score = Math.max(_matchScore(title, needle), _matchScore(appId, needle));
      if (score < 0)
        continue;
      matches.push({
        "win": win,
        "title": title,
        "appId": appId,
        "score": score
      });
    }
    matches.sort((a, b) => b.score - a.score);
    matches = matches.slice(0, 10);

    var launcherItems = [];
    for (var j = 0; j < matches.length; j++) {
      var entry = matches[j].win;
      var score = matches[j].score / 100;

      // Get icon name from DesktopEntry if available, otherwise use appId
      var iconName = entry.appId;
      var appEntry = ThemeIcons.findAppEntry(entry.appId);
      if (appEntry && appEntry.icon) {
        iconName = appEntry.icon;
      }

      launcherItems.push({
                           "name": entry.title || entry.appId,
                           "description": entry.appId,
                           "icon": iconName || "application-x-executable",
                           "isTablerIcon": false,
                           "badgeIcon": "app-window",
                           "_score": score,
                           "provider": root,
                           "windowId": entry.id,
                           "onActivate": createActivateHandler(entry)
                         });
    }

    return launcherItems;
  }

  function getAllWindows() {
    var launcherItems = [];

    const windowsModel = NosdCore.listModel("compositor.windows");
    for (var i = 0; i < windowsModel.count; i++) {
      var win = windowsModel.get(i);

      var iconName = win.appId;
      var appEntry = ThemeIcons.findAppEntry(win.appId);
      if (appEntry && appEntry.icon) {
        iconName = appEntry.icon;
      }

      launcherItems.push({
                           "name": win.title || win.appId,
                           "description": win.appId,
                           "icon": iconName || "application-x-executable",
                           "isTablerIcon": false,
                           "badgeIcon": "app-window",
                           "_score": 0,
                           "provider": root,
                           "windowId": win.id,
                           "onActivate": createActivateHandler({
                                                                 "id": win.id
                                                               })
                         });
    }

    return launcherItems;
  }

  function createActivateHandler(windowEntry) {
    return function () {
      if (launcher)
        launcher.close();

      Qt.callLater(() => {
                     NosdCore.call("compositor.focus_window", {
                       id: windowEntry.id
                     });
                   });
    };
  }
}

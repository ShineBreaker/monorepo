import Nosd.Core 1.0
import QtQuick
import qs.Commons
import qs.Services.UI

Item {
  id: root

  // Provider metadata
  property string name: I18n.tr("common.settings")
  property var launcher: null
  property bool handleSearch: Settings.data.appLauncher.enableSettingsSearch
  property string supportedLayouts: "list"
  property string iconMode: Settings.data.appLauncher.iconMode
  // 查询缓存：key = 语言 | 模式 | 搜索词，值为 daemon 返回的原始条目数组。
  property var _cache: ({})
  property var _pending: ({})

  function init() {
    Logger.d("SettingsProvider", "Initialized");
  }

  Connections {
    target: NosdCore
    function onConnectedChanged() {
      if (NosdCore.connected && launcher)
        launcher.updateResults();
    }
  }

  // Check if this provider handles the command
  function handleCommand(searchText) {
    return searchText.startsWith(">settings");
  }

  // Return available commands when user types ">"
  function commands() {
    return [
          {
            "name": ">settings",
            "description": I18n.tr("launcher.providers.settings-search-description"),
            "icon": iconMode === "tabler" ? "settings" : "preferences-system",
            "isTablerIcon": true,
            "isImage": false,
            "onActivate": function () {
              launcher.setSearchText(">settings ");
            }
          }
        ];
  }

  function _resultKey(isCommandMode, term) {
    return I18n.langCode + "|" + (isCommandMode ? "cmd" : "q") + "|" + term;
  }

  function _request(isCommandMode, term, key) {
    if (_pending[key] || !NosdCore.connected)
      return;
    _pending[key] = true;
    const limit = isCommandMode && term === "" ? 500 : 10;
    NosdCore.call("search.settings", {
      "query": term,
      "locale": I18n.langCode,
      "limit": limit
    }, function (ok, result, error) {
      delete _pending[key];
      if (!ok) {
        Logger.w("SettingsProvider", "search.settings failed: " + (error || "unknown error"));
        _cache[key] = [];
      } else {
        _cache[key] = (result && result.items) ? result.items : [];
      }
      if (launcher)
        launcher.updateResults();
    });
  }

  function _decorate(entry, isCommandMode) {
    const label = entry.label || (entry.labelKey ? I18n.tr(entry.labelKey) : "");
    const tabName = entry.tabName || (entry.tabLabel ? I18n.tr(entry.tabLabel) : "");
    const subTabName = entry.subTabName || (entry.subTabLabel ? I18n.tr(entry.subTabLabel) : "");
    const breadcrumb = subTabName ? (tabName + " › " + subTabName) : tabName;
    const score = Number(entry.score || 0) / 10000;
    return {
      "name": label,
      "description": breadcrumb,
      "icon": iconMode === "tabler" ? "settings" : "preferences-system",
      "isTablerIcon": true,
      "isImage": false,
      "_score": isCommandMode ? 0 : (score - 2),
      "provider": root,
      "onActivate": createActivateHandler(entry)
    };
  }

  function getResults(query) {
    if (!query)
      return [];

    const trimmed = query.trim();
    const isCommandMode = trimmed.startsWith(">settings");
    let term = trimmed;
    if (isCommandMode) {
      term = trimmed.substring(9).trim();
    } else {
      if (trimmed.length < 2 || !Settings.data.appLauncher.enableSettingsSearch)
        return [];
    }

    const key = _resultKey(isCommandMode, term);
    if (_cache[key] === undefined) {
      _request(isCommandMode, term, key);
      return [];
    }

    const entries = _cache[key];
    let launcherItems = [];
    for (let i = 0; i < entries.length; i++) {
      const entry = entries[i];
      if (!SettingsSearchUi.isEntryVisible(entry))
        continue;
      launcherItems.push(_decorate(entry, isCommandMode));
    }
    return launcherItems;
  }

  function createActivateHandler(entry) {
    return function () {
      if (launcher)
        launcher.close();

      Qt.callLater(() => {
                     SettingsPanelService.openToEntry(entry, launcher.screen);
                   });
    };
  }
}

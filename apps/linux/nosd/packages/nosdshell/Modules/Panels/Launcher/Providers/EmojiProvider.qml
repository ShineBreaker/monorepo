import Nosd.Core 1.0
import QtQuick
import Quickshell
import qs.Commons

Item {
  id: root

  // Provider metadata
  property string name: I18n.tr("launcher.providers.emoji")
  property var launcher: null
  property string iconMode: Settings.data.appLauncher.iconMode
  property bool handleSearch: false
  property string supportedLayouts: "grid" // Only grid layout for emoji
  property int preferredGridColumns: 7 // More columns for compact emoji display
  property real preferredGridCellRatio: 1.15 // Slightly taller than wide to accommodate label
  property bool supportsAutoPaste: true // Emoji can be auto-pasted
  property bool ignoreDensity: false // Emoji should scale with launcher density

  property string selectedCategory: "recent"
  property bool showsCategories: true // Default to showing categories
  property var _cache: ({})
  property var _pending: ({})

  // Empty state message for category view
  readonly property string emptyBrowsingMessage: selectedCategory === "recent" ? I18n.tr("launcher.providers.emoji-no-recent") : ""

  property var categoryIcons: ({
                                 "all": "apps",
                                 "recent": "clock",
                                 "people": "user",
                                 "animals": "paw",
                                 "nature": "leaf",
                                 "food": "apple",
                                 "activity": "run",
                                 "travel": "plane",
                                 "objects": "home",
                                 "symbols": "star",
                                 "flags": "flag"
                               })

  property var categories: ["all", "recent", "people", "animals", "nature", "food", "activity", "travel", "objects", "symbols", "flags"]

  function getCategoryName(category) {
    const names = {
      "all": I18n.tr("launcher.categories.all"),
      "recent": I18n.tr("launcher.categories.emoji-recent"),
      "people": I18n.tr("launcher.categories.emoji-people"),
      "animals": I18n.tr("launcher.categories.emoji-animals"),
      "nature": I18n.tr("launcher.categories.emoji-nature"),
      "food": I18n.tr("launcher.categories.emoji-food"),
      "activity": I18n.tr("launcher.categories.emoji-activity"),
      "travel": I18n.tr("launcher.categories.emoji-travel"),
      "objects": I18n.tr("launcher.categories.emoji-objects"),
      "symbols": I18n.tr("launcher.categories.emoji-symbols"),
      "flags": I18n.tr("launcher.categories.emoji-flags")
    };
    return names[category] || category;
  }


  // Initialize provider
  function init() {
    Logger.d("EmojiProvider", "Initialized");
  }

  Connections {
    target: NosdCore
    function onConnectedChanged() {
      if (NosdCore.connected && launcher)
        launcher.updateResults();
    }
  }

  function selectCategory(category) {
    selectedCategory = category;
    if (launcher) {
      launcher.updateResults();
    }
  }

  function onOpened() {
    // Always reset to "recent" category when opening
    selectedCategory = "recent";
    _cache = ({});
    _pending = ({});
    if (launcher)
      launcher.updateResults();
  }

  // Check if this provider handles the command
  function handleCommand(searchText) {
    return searchText.startsWith(">emoji");
  }

  // Return available commands when user types ">"
  function commands() {
    return [
          {
            "name": ">emoji",
            "description": I18n.tr("launcher.providers.emoji-search-description"),
            "icon": iconMode === "tabler" ? "mood-smile" : "face-smile",
            "isTablerIcon": true,
            "isImage": false,
            "onActivate": function () {
              launcher.setSearchText(">emoji ");
            }
          }
        ];
  }

  function _resultKey(useSearch, query) {
    return useSearch ? ("q|" + query) : ("c|" + selectedCategory);
  }

  function _request(key, useSearch, query) {
    if (_pending[key] || !NosdCore.connected)
      return;
    _pending[key] = true;
    const args = useSearch ? {
      "query": query,
      "limit": 300
    } : {
      "query": "",
      "category": selectedCategory,
      "limit": selectedCategory === "recent" ? 25 : 2000
    };
    NosdCore.call("search.emoji", args, function (ok, result, error) {
      delete _pending[key];
      if (!ok) {
        Logger.w("EmojiProvider", "search.emoji failed: " + (error || "unknown error"));
        _cache[key] = [];
      } else {
        _cache[key] = (result && result.items) ? result.items : [];
      }
      if (launcher)
        launcher.updateResults();
    });
  }

  function _recordUsage(emojiChar) {
    if (!emojiChar)
      return;
    _cache = ({});
    NosdCore.call("search.record_emoji", {
      "emoji": emojiChar
    });
  }

  // Get search results
  function getResults(searchText) {
    if (!searchText.startsWith(">emoji")) {
      return [];
    }
    if (!NosdCore.connected)
      return [];

    const query = searchText.slice(6).trim();
    const useSearch = query !== "" || selectedCategory === "all";
    const key = _resultKey(useSearch, query);
    if (_cache[key] === undefined) {
      _request(key, useSearch, query);
      return [{
        "name": I18n.tr("launcher.providers.emoji-loading"),
        "description": I18n.tr("launcher.providers.emoji-loading-description"),
        "icon": iconMode === "tabler" ? "refresh" : "view-refresh",
        "isTablerIcon": true,
        "isImage": false,
        "onActivate": function () {}
      }];
    }
    return _cache[key].map(formatEmojiEntry);
  }

  // Format an emoji entry for the results list
  function formatEmojiEntry(emoji) {
    let title = emoji.name;
    let description = (emoji.keywords || []).join(", ");

    if (emoji.category) {
      description += " • Category: " + emoji.category;
    }

    const emojiChar = emoji.emoji;

    return {
      "name": title,
      "description": description,
      "icon": null,
      "isImage": false,
      "displayString": emojiChar,
      "autoPasteText": emojiChar,
      "provider": root,
      "usageCount": emoji.usageCount || 0,
      "onAutoPaste": function () {
        root._recordUsage(emojiChar);
      },
      "onActivate": function () {
        root._recordUsage(emojiChar);
        NosdCore.call("clipboard.copy_text", {
          "text": emojiChar
        });
        if (launcher)
          launcher.close();
      }
    };
  }
}

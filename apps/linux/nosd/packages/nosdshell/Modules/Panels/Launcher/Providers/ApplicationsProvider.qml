import Nosd.Core 1.0
import QtQuick
import Quickshell
import qs.Commons
import qs.Services.Compositor
import qs.Services.UI

Item {
  id: root

  property var launcher: null
  property string name: I18n.tr("launcher.providers.applications")
  property bool handleSearch: true
  property var entries: []
  // 应用列表来自 daemon 的 search.apps topic（rows listModel）；
  // DDE mini view 的分类列表也在同一份数据上过滤。
  property var allApps: []
  property string supportedLayouts: "both"
  property bool isDefaultProvider: true // This provider handles empty search
  property bool ignoreDensity: false // Apps should scale with launcher density
  property bool trackUsage: true // Track usage frequency for "most used" sorting

  // Category support
  property string selectedCategory: "all"
  property bool showsCategories: true // Default to showing categories
  property var categories: ["all", "Pinned", "AudioVideo", "Chat", "Development", "Education", "Game", "Graphics", "Network", "Office", "System", "Misc", "WebBrowser"]
  property var availableCategories: ["all"] // Reactive property for available categories

  // DDE views select one of the 11 DDE buckets (ddeCategories); "all" is the
  // default every-apps view DDE opens on.
  property string ddeCategory: "all"
  // 查询缓存：key = 模式 | 搜索词 | 语言，值为 daemon 返回条目的包装。
  property var _searchCache: ({})
  property var _searchPending: ({})

  property var categoryIcons: ({
                                 "all": "apps",
                                 "Pinned": "pin",
                                 "AudioVideo": "music",
                                 "Chat": "message-circle",
                                 "Development": "code",
                                 "Education": "school" // Includes Science
                                              ,
                                 "Game": "device-gamepad",
                                 "Graphics": "brush",
                                 "Network": "wifi",
                                 "Office": "file-text",
                                 "System": "device-desktop" // Includes Settings and Utility
                                           ,
                                 "Misc": "dots",
                                 "WebBrowser": "world"
                               })

  function getCategoryName(category) {
    const names = {
      "all": I18n.tr("launcher.categories.all"),
      "Pinned": I18n.tr("launcher.categories.pinned"),
      "AudioVideo": I18n.tr("launcher.categories.audiovideo"),
      "Chat": I18n.tr("launcher.categories.chat"),
      "Development": I18n.tr("launcher.categories.development"),
      "Education": I18n.tr("launcher.categories.education"),
      "Game": I18n.tr("launcher.categories.game"),
      "Graphics": I18n.tr("launcher.categories.graphics"),
      "Network": I18n.tr("common.network"),
      "Office": I18n.tr("launcher.categories.office"),
      "System": I18n.tr("launcher.categories.system"),
      "Misc": I18n.tr("launcher.categories.misc"),
      "WebBrowser": I18n.tr("launcher.categories.webbrowser")
    };
    return names[category] || getDDECategoryName(category);
  }

  // ---------------------------------------------------------------
  // DDE 15 categories (DESIGN §3.4.1). The 11 DDE buckets replace the
  // Noctalia category set in the fullscreen/mini DDE views; the legacy
  // lists above stay for the legacy panel and for search filtering.
  // Mapping mirrors deepin-daemon launcher/category.go (xCategories).
  // ---------------------------------------------------------------
  readonly property var ddeCategories: ["Internet", "Chat", "Music", "Video", "Graphics", "Game", "Office", "Reading", "Development", "System", "Others"]

  // desktop-entry Categories (lowercase) -> DDE bucket; unmapped keys fall
  // back to the most frequent mapped key, ignoring Others
  readonly property var ddeCategoryMap: ({
                                           "network": "Internet",
                                           "webbrowser": "Internet",
                                           "email": "Internet",
                                           "instantmessaging": "Chat",
                                           "chat": "Chat",
                                           "audio": "Music",
                                           "music": "Music",
                                           "player": "Music",
                                           "video": "Video",
                                           "audiovideo": "Video",
                                           "graphics": "Graphics",
                                           "2dgraphics": "Graphics",
                                           "3dgraphics": "Graphics",
                                           "photography": "Graphics",
                                           "game": "Game",
                                           "actiongame": "Game",
                                           "adventuregame": "Game",
                                           "arcadegame": "Game",
                                           "boardgame": "Game",
                                           "office": "Office",
                                           "wordprocessor": "Office",
                                           "spreadsheet": "Office",
                                           "science": "Office",
                                           "education": "Office",
                                           "news": "Reading",
                                           "translation": "Reading",
                                           "development": "Development",
                                           "ide": "Development",
                                           "webdevelopment": "Development",
                                           "system": "System",
                                           "settings": "System",
                                           "utility": "System",
                                           "filemanager": "System",
                                           "terminalemulator": "System"
                                         })

  function getDDECategoryName(category) {
    const names = {
      // No bucket selected yet: the nav and the pinned title say "all apps"
      // rather than leaking the internal key (miniframeswitchbtn.cpp:52-70).
      "all": I18n.tr("launcher.dde.all-apps"),
      "Internet": I18n.tr("launcher.dde.categories.internet"),
      "Chat": I18n.tr("launcher.dde.categories.chat"),
      "Music": I18n.tr("launcher.dde.categories.music"),
      "Video": I18n.tr("launcher.dde.categories.video"),
      "Graphics": I18n.tr("launcher.dde.categories.graphics"),
      "Game": I18n.tr("launcher.dde.categories.game"),
      "Office": I18n.tr("launcher.dde.categories.office"),
      "Reading": I18n.tr("launcher.dde.categories.reading"),
      "Development": I18n.tr("launcher.dde.categories.development"),
      "System": I18n.tr("launcher.dde.categories.system"),
      "Others": I18n.tr("launcher.dde.categories.others")
    };
    return names[category] || category;
  }

  // Primary DDE bucket for an app (entry.Categories).
  // Single category -> its mapping; multiple -> most frequent, Others ignored.
  function getDDECategory(app) {
    if (!app)
      return "Others";

    const raw = getAppCategories(app);
    if (raw.length === 0)
      return "Others";

    if (raw.length === 1) {
      const mapped = ddeCategoryMap[raw[0].toLowerCase()];
      return mapped || "Others";
    }

    const counts = {};
    let best = "Others";
    let bestCount = 0;
    for (const cat of raw) {
      const mapped = ddeCategoryMap[cat.toLowerCase()];
      if (!mapped || mapped === "Others")
        continue;
      counts[mapped] = (counts[mapped] || 0) + 1;
      if (counts[mapped] > bestCount) {
        bestCount = counts[mapped];
        best = mapped;
      }
    }
    return best;
  }

  function appMatchesDDECategory(app, category) {
    if (category === "all")
      return true;
    if (category === "Others")
      return getDDECategory(app) === "Others";
    return getDDECategory(app) === category;
  }

  function init() {
    loadApplications();
  }

  function onOpened() {
    // Just update available categories in case pinned apps changed
    updateAvailableCategories();
    // Default to Pinned if there are pinned apps, otherwise all
    if (availableCategories.includes("Pinned")) {
      selectedCategory = "Pinned";
    } else {
      selectedCategory = "all";
    }
    // Set category mode initially (will be updated when getResults is called)
    showsCategories = true;
    // 下次打开重新取 daemon 最新排序与 usageCount；旧结果先保留避免闪烁。
    _invalidateSearchCache();
    if (launcher)
      launcher.updateResults();
  }

  Connections {
    target: NosdCore.topic("search.apps")
    function onRevChanged() {
      Logger.d("ApplicationsProvider", "search.apps changed, reloading applications");
      Qt.callLater(() => root.loadApplications());
    }
  }

  Connections {
    target: NosdCore
    function onConnectedChanged() {
      if (!NosdCore.connected)
        return;
      Qt.callLater(() => {
        root.loadApplications();
        if (root.launcher)
          root.launcher.updateResults();
      });
    }
  }

  function selectCategory(category) {
    selectedCategory = category;
    if (launcher) {
      launcher.updateResults();
    }
  }

  // DDE views select one of the 11 buckets; the legacy selectedCategory is
  // left untouched so switching back to the legacy view keeps its state.
  function selectDDECategory(category) {
    if (ddeCategory !== category) {
      ddeCategory = category;
    }
    if (launcher) {
      launcher.updateResults();
    }
  }

  function getAppCategories(app) {
    if (!app)
      return [];

    const result = [];

    if (app.categories) {
      if (Array.isArray(app.categories)) {
        for (let cat of app.categories) {
          if (cat && cat.trim && cat.trim() !== '') {
            result.push(cat.trim());
          } else if (cat && typeof cat === 'string' && cat.trim() !== '') {
            result.push(cat.trim());
          }
        }
      } else if (typeof app.categories === 'string') {
        const cats = app.categories.split(';').filter(c => c && c.trim() !== '');
        for (let cat of cats) {
          const trimmed = cat.trim();
          if (trimmed && !result.includes(trimmed)) {
            result.push(trimmed);
          }
        }
      } else if (app.categories.length !== undefined) {
        try {
          for (let i = 0; i < app.categories.length; i++) {
            const cat = app.categories[i];
            if (cat && cat.trim && typeof cat.trim === 'function' && cat.trim() !== '') {
              result.push(cat.trim());
            } else if (cat && typeof cat === 'string' && cat.trim() !== '') {
              result.push(cat.trim());
            }
          }
        } catch (e) {}
      }
    }

    if (app.Categories) {
      const cats = app.Categories.split(';').filter(c => c && c.trim() !== '');
      for (let cat of cats) {
        const trimmed = cat.trim();
        if (trimmed && !result.includes(trimmed)) {
          result.push(trimmed);
        }
      }
    }

    return result;
  }

  function getAppCategory(app) {
    const appCategories = getAppCategories(app);
    if (appCategories.length === 0)
      return null;

    const priorityCategories = ["AudioVideo", "Chat", "WebBrowser", "Game", "Development", "Graphics", "Office", "Education", "System", "Network", "Misc"];

    for (let cat of appCategories) {
      if (cat === "AudioVideo" || cat === "Audio" || cat === "Video") {
        return "AudioVideo";
      }
    }

    if (appCategories.includes("Chat") || appCategories.includes("InstantMessaging")) {
      return "Chat";
    }

    if (appCategories.includes("WebBrowser")) {
      return "WebBrowser";
    }

    // Map Science to Education
    if (appCategories.includes("Science")) {
      return "Education";
    }

    // Map Settings to System
    if (appCategories.includes("Settings")) {
      return "System";
    }

    // Map Utility to System
    if (appCategories.includes("Utility")) {
      return "System";
    }

    for (let priorityCat of priorityCategories) {
      if (appCategories.includes(priorityCat) && root.categories.includes(priorityCat)) {
        return priorityCat;
      }
    }

    return "Misc";
  }

  // Helper function to normalize app IDs for case-insensitive matching
  function normalizeAppId(appId) {
    if (!appId || typeof appId !== 'string')
      return "";
    return appId.toLowerCase().trim();
  }

  // Normalized pinned-key cache. isAppPinned runs inside sort comparators
  // (O(n log n) calls per browse recompute) and inside category scans, so the
  // per-call property-chain read + O(p) linear scan is folded into a Set built
  // once per pinnedApps change.
  property var _pinnedKeySet: null
  property var _appKeys: null
  property var _pinKeys: null

  function pinnedKeySet() {
    if (!_pinnedKeySet) {
      _pinnedKeySet = new Set();
      const pinnedApps = Settings.data.appLauncher.pinnedApps || [];
      for (let i = 0; i < pinnedApps.length; i++)
        _pinnedKeySet.add(normalizeAppId(pinnedApps[i]));
    }
    return _pinnedKeySet;
  }

  // Helper function to check if an app is pinned
  function getPinKey(app) {
    if (!app)
      return "";
    if (_pinKeys) {
      const cachedKey = _pinKeys.get(app);
      if (cachedKey)
        return cachedKey;
    }
    return String(app.id || app.name || "");
  }

  function isAppPinned(app) {
    if (!app)
      return false;
    return pinnedKeySet().has(normalizeAppId(getPinKey(app)));
  }

  function appMatchesCategory(app, category) {
    // Check if app matches the selected category
    if (category === "all")
      return true;

    // Handle Pinned category separately
    if (category === "Pinned") {
      return isAppPinned(app);
    }

    // Get the primary category for this app (first matching standard category)
    const primaryCategory = getAppCategory(app);

    // If app has no matching standard category, don't show it in any category (only in "all")
    if (!primaryCategory)
      return false;

    // Map Audio/Video to AudioVideo
    if (category === "AudioVideo") {
      const appCategories = getAppCategories(app);
      // Show if app has AudioVideo, Audio, or Video
      return appCategories.includes("AudioVideo") || appCategories.includes("Audio") || appCategories.includes("Video");
    }

    // Map Science to Education
    if (category === "Education") {
      const appCategories = getAppCategories(app);
      return appCategories.includes("Education") || appCategories.includes("Science");
    }

    // Map Settings and Utility to System
    if (category === "System") {
      const appCategories = getAppCategories(app);
      return appCategories.includes("System") || appCategories.includes("Settings") || appCategories.includes("Utility");
    }

    // Only show app in its primary category to avoid overlap
    // This ensures each app appears in exactly one category tab
    return category === primaryCategory;
  }

  function getAvailableCategories() {
    const categorySet = new Set();
    let hasAudioVideo = false;
    let hasEducation = false;
    let hasSystem = false;
    let hasPinned = false;

    // Check if there are any pinned apps
    const pinnedApps = Settings.data.appLauncher.pinnedApps || [];
    if (pinnedApps.length > 0) {
      // Verify that at least one pinned app exists in entries
      for (let app of entries) {
        if (isAppPinned(app)) {
          hasPinned = true;
          break;
        }
      }
    }

    for (let app of entries) {
      const appCategories = getAppCategories(app);
      const primaryCategory = getAppCategory(app);

      if (appCategories.includes("AudioVideo") || appCategories.includes("Audio") || appCategories.includes("Video")) {
        hasAudioVideo = true;
      } else if (appCategories.includes("Education") || appCategories.includes("Science")) {
        hasEducation = true;
      } else if (appCategories.includes("System") || appCategories.includes("Settings") || appCategories.includes("Utility")) {
        hasSystem = true;
      } else if (primaryCategory && root.categories.includes(primaryCategory)) {
        categorySet.add(primaryCategory);
      }
    }

    const result = [];

    // Add Pinned category first if there are pinned apps
    if (hasPinned) {
      result.push("Pinned");
    }

    result.push("all");

    if (hasAudioVideo) {
      categorySet.add("AudioVideo");
    }
    if (hasEducation) {
      categorySet.add("Education");
    }
    if (hasSystem) {
      categorySet.add("System");
    }

    for (let cat of root.categories) {
      if (cat !== "all" && cat !== "Pinned" && cat !== "Misc" && categorySet.has(cat)) {
        result.push(cat);
      }
    }

    if (categorySet.has("Misc")) {
      result.push("Misc");
    }

    if (result.length === 1) {
      const fallback = root.categories.filter(c => c !== "Misc");
      fallback.push("Misc");
      return fallback;
    }

    return result;
  }

  function _readTopicApps() {
    const model = NosdCore.listModel("search.apps");
    const rows = [];
    for (let i = 0; i < model.count; i++) {
      const row = model.get(i);
      if (row && row.id)
        rows.push(row);
    }
    return rows;
  }

  function loadApplications() {
    const rows = _readTopicApps();
    allApps = rows;
    entries = rows;
    Logger.d("ApplicationsProvider", `Loaded ${entries.length} applications`);
    // Entry objects were replaced — drop cached result entries so their
    // activation closures don't capture the stale app objects.
    _entryCache = null;
    updateAvailableCategories();
    // Entries can be (re)loaded after the launcher already rendered its last
    // result set — refresh the view so a late topic snapshot is not invisible.
    if (launcher && launcher.updateResults)
      launcher.updateResults();
  }

  function updateAvailableCategories() {
    availableCategories = getAvailableCategories();
  }

  Connections {
    target: Settings.data.appLauncher
    function onPinnedAppsChanged() {
      // Invalidate the pinned-key cache for the new list.
      _pinnedKeySet = null;
      const wasViewingPinned = selectedCategory === "Pinned";
      updateAvailableCategories();

      // If we were viewing Pinned category and it's no longer available, switch to "all"
      if (wasViewingPinned && !availableCategories.includes("Pinned")) {
        selectedCategory = "all";
      }

      // Pinned state feeds the Pinned category AND the pinned-first browse
      // sort, so refresh in every case — not just while viewing Pinned.
      if (launcher) {
        launcher.updateResults();
      }
    }
  }

  function getExecutableName(app) {
    if (!app)
      return "";

    // Try to get executable name from command array
    if (app.command && Array.isArray(app.command) && app.command.length > 0) {
      const cmd = app.command[0];
      // Extract just the executable name from the full path
      const parts = cmd.split('/');
      const executable = parts[parts.length - 1];
      // Remove any arguments or parameters
      return executable.split(' ')[0];
    }

    // Try to get from exec property if available
    if (app.exec) {
      const parts = app.exec.split('/');
      const executable = parts[parts.length - 1];
      return executable.split(' ')[0];
    }

    // Fallback to app id (desktop file name without .desktop)
    if (app.id) {
      return app.id.replace('.desktop', '');
    }

    return "";
  }

  function _invalidateSearchCache() {
    for (let key in _searchCache) {
      if (_searchCache[key])
        _searchCache[key].stale = true;
    }
  }

  function _requestApps(mode, text, key) {
    if (_searchPending[key] || !NosdCore.connected)
      return;
    _searchPending[key] = true;
    const method = mode === "search" ? "search.query" : "search.apps";
    const args = mode === "search" ? {
      "scope": "apps",
      "query": text,
      "locale": I18n.langCode,
      "limit": 20
    } : {
      "query": "",
      "locale": I18n.langCode,
      "limit": 2000
    };
    NosdCore.call(method, args, function (ok, result, error) {
      delete _searchPending[key];
      if (!ok) {
        Logger.w("ApplicationsProvider", method + " failed: " + (error || "unknown error"));
        _searchCache[key] = {
          "items": [],
          "stale": true
        };
      } else {
        _searchCache[key] = {
          "items": (result && result.items) ? result.items : [],
          "stale": false
        };
      }
      if (launcher && launcher.updateResults)
        launcher.updateResults();
    });
  }

  function getResults(query) {
    // Set category mode based on whether there's a query
    const isSearching = !!(query && query.trim() !== "");
    showsCategories = !isSearching;

    const text = isSearching ? query.trim() : "";
    const mode = isSearching ? "search" : "browse";
    const key = mode + "|" + text + "|" + I18n.langCode;
    const cached = _searchCache[key];
    if (!cached || cached.stale)
      _requestApps(mode, text, key);
    if (!cached || !cached.items || cached.items.length === 0)
      return [];

    // DDE views filter the browse grid by the 11-bucket ddeCategory; with
    // showCategories off there is no category UI, so the filter pins to "all".
    const effectiveCategory = Settings.data.appLauncher.showCategories ? ddeCategory : "all";
    let apps = cached.items.slice();
    if (!isSearching && effectiveCategory !== "all")
      apps = apps.filter(app => appMatchesDDECategory(app, effectiveCategory));

    // Pinned 以启动器设置（Settings.data.appLauncher.pinnedApps）为准；
    // 其余顺序沿用 daemon 返回（搜索按相关度，浏览按频次/名称）。
    const pinned = [];
    const rest = [];
    for (const app of apps) {
      if (isAppPinned(app))
        pinned.push(app);
      else
        rest.push(app);
    }
    if (!isSearching && !Settings.data.appLauncher.sortByMostUsed)
      rest.sort((a, b) => (a.name || "").localeCompare(b.name || ""));
    return pinned.concat(rest).map(app => createResultEntry(app, isSearching ? app.score : undefined));
  }

  // Result-entry cache keyed by the app object. Browse recomputes used to
  // rebuild every entry (fresh object + activation closure) on each open;
  // reusing them keeps object identity stable across close/open cycles so
  // view delegates don't re-evaluate their bindings. A WeakMap keyed by the
  // app object self-invalidates when loadApplications() replaces the entry
  // objects (a stale closure would launch the old app), and is cleared there
  // explicitly as well.
  property var _entryCache: null

  function createResultEntry(app, score) {
    if (!_entryCache)
      _entryCache = new WeakMap();
    let entry = _entryCache.get(app);
    if (!entry) {
      entry = {
        "appId": getPinKey(app),
        "usageKey": getAppKey(app),
        "variantKey": getAppKey(app),
        "usageCount": app.usageCount || 0,
        "name": app.name || "Unknown",
        "description": app.genericName || app.comment || "",
        "icon": app.icon || "application-x-executable",
        "isImage": false,
        "_score": 0,
        "provider": root,
        "onActivate": function () {
          // Close the launcher/SmartPanel immediately without any animations.
          // Ensures we are not preventing the future focusing of the app
          if (launcher)
            launcher.closeImmediately();

          // Defer execution to next event loop iteration to ensure panel is fully closed
          Qt.callLater(() => {
            Logger.d("ApplicationsProvider", `Launching: ${app.name} (App ID: ${app.id || "unknown"})`);
            CompositorUi.launchDesktopEntry(app);
          });
        }
      };
      _entryCache.set(app, entry);
    }
    // _score 为跨 provider 排序键：daemon 0..10000 分归一化到 0..1。
    entry._score = (score !== undefined ? Number(score) / 10000 : 0);
    return entry;
  }

  // -------------------------
  // Item actions for launcher delegate
  function getItemActions(item) {
    if (!item || !item.appId)
      return [];
    const pinned = pinnedKeySet().has(normalizeAppId(item.appId));
    return [
          {
            "icon": pinned ? "unpin" : "pin",
            "tooltip": pinned ? I18n.tr("common.unpin") : I18n.tr("common.pin"),
            "action": function () {
              togglePin(item.appId);
            }
          }
        ];
  }

  // 产品语义:启动器 Pinned 分类与任务栏 pinnedApps 是两套独立存储(不重构)。
  // 置顶 ID 以 normalizeAppId(小写+trim)比对,与 DockMenu.getDesktopEntryId
  // 归一化后的 desktop entry ID 同一口径。启动器置顶单向同步到 dock:
  // pin 时若 dock 缺该 ID 则追加;launcher 取消置顶不碰 dock(dock 由 DockMenu 单独管理)。
  function togglePin(appId) {
    if (!appId)
      return;
    const normalizedId = normalizeAppId(appId);
    let arr = (Settings.data.appLauncher.pinnedApps || []).slice();
    const idx = arr.findIndex(pinnedId => normalizeAppId(pinnedId) === normalizedId);
    if (idx >= 0) {
      arr.splice(idx, 1);
    } else {
      arr.push(appId);
      try {
        const dockPinned = (Settings.data.dock.pinnedApps || []).slice();
        const dockHit = dockPinned.some(pinnedId => normalizeAppId(pinnedId) === normalizedId);
        if (!dockHit) {
          dockPinned.push(appId);
          Settings.data.dock.pinnedApps = dockPinned;
        }
      } catch (e) {
        Logger.w("ApplicationsProvider", "sync pin to dock failed: " + e);
      }
    }
    Settings.data.appLauncher.pinnedApps = arr;
  }

  // -------------------------
  // Usage tracking helpers
  function getAppKey(app) {
    if (!app)
      return "unknown";
    if (_appKeys) {
      const cachedKey = _appKeys.get(app);
      if (cachedKey)
        return cachedKey;
    }
    if (app.id)
      return String(app.id);
    if (app.command && app.command.join)
      return app.command.join(" ");
    return String(app.name || "unknown");
  }

}

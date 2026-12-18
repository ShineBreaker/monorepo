import QtQuick
import Quickshell
import "Helpers/LauncherNavigation.js" as LauncherNav
import "Providers"

import qs.Commons
import qs.Services.Keyboard
import qs.Services.UI
import qs.Widgets

// Non-visual launcher state: providers, search text, results, selection,
// activation, plugin-provider sync, usage sorting. The fullscreen and mini DDE
// views consume one instance each and only build UI on top of it.
// Root is an (invisible) Item so the provider Items can be children.
Item {
  id: root
  visible: false

  // ---------------------------------------------------------------
  // Owner hooks (set by the view)
  // ---------------------------------------------------------------
  signal requestClose            // soft close (with animation)
  signal requestCloseImmediately  // immediate close, used on app launch

  property var screen: null
  property bool isOpen: false

  readonly property string searchText: _searchText
  readonly property int selectedIndex: _selectedIndex
  readonly property var results: _results
  readonly property var providers: _providers
  readonly property var activeProvider: _activeProvider
  readonly property var currentProvider: _activeProvider || appsProvider
  readonly property var appsProvider: _providersById["appsProvider"] || null
  readonly property var clipboardProvider: _providersById["clipProvider"] || null

  // Provider id -> instance; id is the Item id (e.g. appsProvider)
  property var _providersById: ({})

  // Internal state — only mutated by the functions below
  property string _searchText: ""
  property int _selectedIndex: 0
  property var _results: []
  property var _providers: []
  property var _activeProvider: null
  property var _pluginProviderInstances: ({})
  property var _pluginProviderComponents: ({})

  // ---------------------------------------------------------------
  // Geometry helpers (DESIGN §3.4.1, gxde-launcher calculate_util.cpp)
  // ---------------------------------------------------------------
  // Cell width budget: screen <= 1440 -> 170 px, otherwise 200 px
  function cellBudget(screenWidth) {
    return screenWidth <= 1440 ? 170 : 200;
  }

  function cellSpacing(screenWidth) {
    return screenWidth <= 1440 ? 10 : 14;
  }

  // Columns for a grid of `gridWidth` px
  function gridColumnsFor(gridWidth, screenWidth) {
    const budget = cellBudget(screenWidth);
    return Math.max(1, Math.floor(gridWidth / budget));
  }

  function iconSizeFor(cellWidth) {
    return Math.round(cellWidth * Settings.data.appLauncher.iconRatio);
  }

  // Density (compact/default/comfortable) scales the DDE list/grid metrics;
  // both views share these so page navigation stays aligned with the rows.
  readonly property string densityName: Settings.data.appLauncher.density || "default"
  readonly property int listRowHeight: densityName === "compact" ? Math.round(32 * Settings.data.ui.rowHeightScale) : (densityName === "comfortable" ? Math.round(44 * Settings.data.ui.rowHeightScale) : Style.launcherMiniRowHeight)
  readonly property int listIconSize: densityName === "compact" ? 20 : (densityName === "comfortable" ? 28 : 24)
  // Fullscreen grid cell budget scale — the icon (cell × iconRatio) follows.
  readonly property real cellScale: densityName === "compact" ? 0.85 : (densityName === "comfortable" ? 1.15 : 1.0)

  // ---------------------------------------------------------------
  // Lifecycle
  // ---------------------------------------------------------------
  onIsOpenChanged: {
    if (isOpen) {
      onOpened();
    } else {
      onClosed();
    }
  }

  function onOpened() {
    // Results populate asynchronously as providers come up
    Qt.callLater(() => {
      syncPluginProviders(false);
      for (let provider of _providers) {
        if (provider.onOpened)
          provider.onOpened();
      }
      // The views' layer surfaces persist for the whole session
      // and updateResults() flags input changes that arrived
      // while closed — recompute only when something actually
      // changed, so grid and list delegates survive the
      // close/open cycle instead of being re-incubated.
      if (_resultsDirty)
        updateResults();
    });
  }

  function onClosed() {
    // Freeze the result set (and the search/provider state it was computed
    // from) instead of clearing it: the views' layer surfaces persist for
    // the whole session, so delegates can survive the close/open cycle.
    // Inputs that change while closed are flagged via _resultsDirty inside
    // updateResults(); clearing the search text is one such input.
    if (Settings.data.appLauncher.clearSearchOnClose) {
      _searchText = "";
      _resultsDirty = true;
    }
    _selectedIndex = 0;
    for (let provider of _providers) {
      if (provider.onClosed)
        provider.onClosed();
    }
  }

  function close() {
    requestClose();
  }

  function closeImmediately() {
    requestCloseImmediately();
  }

  // ---------------------------------------------------------------
  // Search / results
  // ---------------------------------------------------------------
  function setSearchText(text) {
    text = text || "";
    if (_searchText === text)
      return;
    _searchText = text;
    updateResults();
  }

  // Provider change events (desktop-entry rescans, clipboard, pinned edits)
  // can arrive in bursts; coalescing through callLater collapses a burst into
  // one recompute and turns nested re-entry during the _results write into an
  // iteration instead of recursion. While closed, the recompute is deferred:
  // the change is flagged here and applied once on the next open, so no
  // UI-thread work runs for an invisible surface.
  property bool _updateQueued: false

  // True whenever an input to _results (provider data, search text, usage,
  // settings) changed after the last recompute — including "never computed",
  // so the first open always populates.
  property bool _resultsDirty: true

  function updateResults() {
    if (!root.isOpen) {
      // Keep the frozen result set for the persistent surface; remember the
      // inputs changed and recompute once on the next open.
      _resultsDirty = true;
      return;
    }
    if (_updateQueued)
      return;
    _updateQueued = true;
    Qt.callLater(_updateResultsNow);
  }

  function _updateResultsNow() {
    _updateQueued = false;
    _resultsDirty = false;
    const text = _searchText;
    // _results is assigned once at the end — clearing first would force the
    // view through a full delegate teardown + re-incubation per keystroke.
    let newActiveProvider = null;

    if (text.startsWith(">")) {
      for (let provider of _providers) {
        if (provider.handleCommand && provider.handleCommand(text)) {
          newActiveProvider = provider;
          _results = provider.getResults(text);
          break;
        }
      }

      if (!newActiveProvider) {
        let allCommands = [];
        for (let provider of _providers) {
          if (provider.commands)
            allCommands = allCommands.concat(provider.commands());
        }
        if (text === ">") {
          _results = allCommands;
        } else if (text.length > 1) {
          const query = text.substring(1);
          if (typeof FuzzySort !== 'undefined') {
            const fuzzyResults = FuzzySort.go(query, allCommands, {
                                                "keys": ["name"],
                                                "limit": 50
                                              });
            _results = fuzzyResults.map(result => result.obj);
          } else {
            const queryLower = query.toLowerCase();
            _results = allCommands.filter(cmd => (cmd.name || "").toLowerCase().includes(queryLower));
          }
        }
      }
    } else {
      let allResults = [];
      for (let provider of _providers) {
        if (provider.handleSearch) {
          const providerResults = provider.getResults(text);
          allResults = allResults.concat(providerResults);
        }
      }

      // Sort by _score (higher = better match); items without _score go first
      if (text.trim() !== "") {
        const boostByUsage = Settings.data.appLauncher.sortByMostUsed;

        allResults.sort((a, b) => {
          let sa = a._score !== undefined ? a._score : 0;
          let sb = b._score !== undefined ? b._score : 0;

          // Boost frequently used items from tracked providers.
          // _score is normalized 0-1, so the boost is scaled to
          // nudge rather than overwhelm.
          if (boostByUsage) {
            if (a.provider && a.provider.trackUsage && a.usageKey) {
              sa += 0.1 * Math.log2(1 + ShellState.getLauncherUsageCount(a.usageKey));
            }
            if (b.provider && b.provider.trackUsage && b.usageKey) {
              sb += 0.1 * Math.log2(1 + ShellState.getLauncherUsageCount(b.usageKey));
            }
          }

          return sb - sa;
        });
      }
      _results = allResults;
    }

    _activeProvider = newActiveProvider;
    _selectedIndex = 0;
  }

  // ---------------------------------------------------------------
  // Provider registration — API kept identical for plugin providers
  // ---------------------------------------------------------------
  // Provider id -> instance, keyed by the explicit string passed here so the
  // views can look a provider up by a stable name (appsProvider etc.).
  // Writing the same object back does not notify. appsProvider is bound
  // while this map is still empty, and it stayed null, so the fullscreen
  // grid filtered every result out.
  function _publishProvidersById() {
    _providersById = Object.assign({}, _providersById);
  }

  function registerProvider(provider, id) {
    _providers.push(provider);
    provider.launcher = root;
    if (provider.init)
      provider.init();
    if (id) {
      _providersById[id] = provider;
      _publishProvidersById();
    }
  }

  function registerProviderWithId(provider, id) {
    if (!id)
      return;
    registerProvider(provider, id);
  }

  function unregisterProvider(provider, id) {
    const idx = _providers.indexOf(provider);
    if (idx >= 0)
      _providers.splice(idx, 1);
    if (id && _providersById[id]) {
      delete _providersById[id];
      _publishProvidersById();
    }
    if (provider.launcher === root)
      provider.launcher = null;
    if (_activeProvider === provider)
      _activeProvider = null;
  }

  // The DDE views' layer surfaces persist for the whole session, so a
  // Component.onCompleted gate would only evaluate the setting once — sync
  // registration on every toggle instead.
  function syncClipboardProvider() {
    const want = Settings.data.appLauncher.enableClipboardHistory;
    const have = _providers.indexOf(clipProvider) !== -1;
    if (want === have)
      return;
    if (want) {
      registerProviderWithId(clipProvider, "clipProvider");
      Logger.d("Launcher", "Registered: ClipboardProvider");
    } else {
      unregisterProvider(clipProvider, "clipProvider");
      Logger.d("Launcher", "Unregistered: ClipboardProvider");
    }
    // updateResults() itself defers the recompute while closed (dirty flag),
    // so a setting flip with the launcher hidden still refreshes on next open.
    updateResults();
  }

  function syncPluginProviders(openNewProviders = true) {
    const registeredIds = LauncherProviderRegistry.getPluginProviders();
    let changed = false;

    // Remove providers that are no longer registered or whose component was
    // replaced by a plugin reload. Each model owns its instance because the
    // provider's launcher reference is model-specific.
    for (let existingId in _pluginProviderInstances) {
      const currentComponent = LauncherProviderRegistry.getProviderComponent(existingId);
      if (registeredIds.indexOf(existingId) === -1 || _pluginProviderComponents[existingId] !== currentComponent) {
        const instance = _pluginProviderInstances[existingId];
        const idx = _providers.indexOf(instance);
        if (idx >= 0)
          _providers.splice(idx, 1);
        if (root.isOpen && instance && instance.onClosed)
          instance.onClosed();
        if (instance && instance.destroy)
          instance.destroy();
        delete _pluginProviderInstances[existingId];
        delete _pluginProviderComponents[existingId];
        if (_providersById[existingId]) {
          delete _providersById[existingId];
          _publishProvidersById();
        }
        Logger.d("Launcher", "Removed plugin provider:", existingId);
        changed = true;
      }
    }

    // Create a model-owned instance for each registered plugin provider.
    for (let i = 0; i < registeredIds.length; i++) {
      const providerId = registeredIds[i];
      if (_pluginProviderInstances[providerId])
        continue;

      const component = LauncherProviderRegistry.getProviderComponent(providerId);
      const instance = LauncherProviderRegistry.createProviderInstance(providerId, root);
      if (instance) {
        _pluginProviderInstances[providerId] = instance;
        _pluginProviderComponents[providerId] = component;
        _providers.push(instance);
        _providersById[providerId] = instance;
        _publishProvidersById();
        if (openNewProviders && root.isOpen && instance.onOpened)
          instance.onOpened();
        Logger.d("Launcher", "Created plugin provider for launcher:", providerId);
        changed = true;
      }
    }

    if (changed) {
      updateResults();
    }
  }

  Connections {
    target: LauncherProviderRegistry
    function onPluginProviderRegistryUpdated() {
      root.syncPluginProviders();
    }
  }

  // ---------------------------------------------------------------
  // Selection
  // ---------------------------------------------------------------
  function clampIndex() {
    if (_selectedIndex >= _results.length)
      _selectedIndex = Math.max(0, _results.length - 1);
    if (_selectedIndex < 0)
      _selectedIndex = 0;
  }

  function selectNextWrapped() {
    _selectedIndex = LauncherNav.selectNextWrapped(_selectedIndex, _results.length, true);
  }

  function selectPreviousWrapped() {
    _selectedIndex = LauncherNav.selectPreviousWrapped(_selectedIndex, _results.length, true);
  }

  function selectFirst() {
    _selectedIndex = LauncherNav.selectFirst();
  }

  function selectLast() {
    _selectedIndex = LauncherNav.selectLast(_results.length);
  }

  function selectNextPage(entryHeight) {
    _selectedIndex = LauncherNav.selectNextPage(_selectedIndex, _results.length, entryHeight || listRowHeight);
  }

  function selectPreviousPage(entryHeight) {
    _selectedIndex = LauncherNav.selectPreviousPage(_selectedIndex, _results.length, entryHeight || listRowHeight);
  }

  // Column is preserved across rows and (for the free view) sections
  function selectNextRow(columns) {
    _selectedIndex = LauncherNav.selectNextRow(_selectedIndex, _results.length, Math.max(1, columns));
  }

  function selectPreviousRow(columns) {
    _selectedIndex = LauncherNav.selectPreviousRow(_selectedIndex, _results.length, Math.max(1, columns));
  }

  function selectNextColumn(columns) {
    _selectedIndex = LauncherNav.selectNextColumn(_selectedIndex, _results.length, Math.max(1, columns));
  }

  function selectPreviousColumn(columns) {
    _selectedIndex = LauncherNav.selectPreviousColumn(_selectedIndex, _results.length, Math.max(1, columns));
  }

  function selectIndex(index) {
    if (index >= 0 && index < _results.length)
      _selectedIndex = index;
  }

  // Select + activate a result object taken from a view's model array (e.g.
  // the fullscreen grid's filtered appResults) — the delegate's `index` alone
  // does not line up with _results there. Do NOT pass the injected `modelData`
  // context property: Qt re-boxes JS objects per delegate, so identity tests
  // against _results always fail.
  function activateItem(item) {
    const idx = _results.indexOf(item);
    if (idx < 0)
      return;
    _selectedIndex = idx;
    activate();
  }

  // ---------------------------------------------------------------
  // Activation
  // ---------------------------------------------------------------
  function activate() {
    clampIndex();
    if (_results.length === 0 || !_results[_selectedIndex])
      return;

    const item = _results[_selectedIndex];
    const provider = item.provider || currentProvider;

    // Usage tracking for providers that opt in ("most used" sorting)
    if (Settings.data.appLauncher.sortByMostUsed && provider && provider.trackUsage && item.usageKey) {
      ShellState.recordLauncherUsage(item.usageKey);
      // Usage feeds the "most used" browse sort; the launcher closes right
      // after activation, so flag the recompute for the next open.
      _resultsDirty = true;
    }

    // Auto-paste (clipboard provider)
    if (Settings.data.appLauncher.autoPasteClipboard && provider && provider.supportsAutoPaste && item.autoPasteText) {
      if (item.onAutoPaste)
        item.onAutoPaste();
      closeImmediately();
      Qt.callLater(() => {
        ClipboardService.pasteText(item.autoPasteText);
      });
      return;
    }

    if (item.onActivate)
      item.onActivate();
  }

  // Delete selected item (clipboard entries)
  function deleteSelected() {
    clampIndex();
    if (_selectedIndex >= 0 && _results && _results[_selectedIndex]) {
      const item = _results[_selectedIndex];
      const provider = item.provider || currentProvider;
      if (provider && provider.canDeleteItem && provider.canDeleteItem(item))
        provider.deleteItem(item);
    }
  }

  function checkKey(event, settingName) {
    return Keybinds.checkKey(event, settingName, Settings);
  }

  // ---------------------------------------------------------------
  // Providers — files and API untouched so plugin providers keep working
  // ---------------------------------------------------------------
  ApplicationsProvider {
    id: appsProvider
    Component.onCompleted: {
      registerProviderWithId(this, "appsProvider");
      Logger.d("Launcher", "Registered: ApplicationsProvider");
    }
  }

  ClipboardProvider {
    id: clipProvider
    Component.onCompleted: root.syncClipboardProvider()
  }

  Connections {
    target: Settings.data.appLauncher
    function onEnableClipboardHistoryChanged() {
      root.syncClipboardProvider();
    }
    // These settings feed getResults()/_updateResultsNow() directly and used
    // to be refreshed only by the unconditional recompute on open; with that
    // recompute gone they must flag it themselves (deferred while closed).
    function onSortByMostUsedChanged() {
      root.updateResults();
    }
    function onShowCategoriesChanged() {
      root.updateResults();
    }
  }

  CommandProvider {
    id: cmdProvider
    Component.onCompleted: {
      registerProviderWithId(this, "cmdProvider");
      Logger.d("Launcher", "Registered: CommandProvider");
    }
  }

  EmojiProvider {
    id: emojiProvider
    Component.onCompleted: {
      registerProviderWithId(this, "emojiProvider");
      Logger.d("Launcher", "Registered: EmojiProvider");
    }
  }

  CalculatorProvider {
    id: calcProvider
    Component.onCompleted: {
      registerProviderWithId(this, "calcProvider");
      Logger.d("Launcher", "Registered: CalculatorProvider");
    }
  }

  SettingsProvider {
    id: settingsProvider
    Component.onCompleted: {
      registerProviderWithId(this, "settingsProvider");
      Logger.d("Launcher", "Registered: SettingsProvider");
    }
  }

  SessionProvider {
    id: sessionProvider
    Component.onCompleted: {
      registerProviderWithId(this, "sessionProvider");
      Logger.d("Launcher", "Registered: SessionProvider");
    }
  }

  WindowsProvider {
    id: windowsProvider
    Component.onCompleted: {
      registerProviderWithId(this, "windowsProvider");
      Logger.d("Launcher", "Registered: WindowsProvider");
    }
  }
}

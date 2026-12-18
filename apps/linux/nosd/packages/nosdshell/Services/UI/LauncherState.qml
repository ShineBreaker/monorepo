pragma Singleton

import QtQuick
import Quickshell
import qs.Commons
import qs.Services.UI

// Single owner of the DDE launcher (DESIGN §3.4). Both views — the fullscreen
// layer surfaces and the mini window — open through here, so the taskbar item,
// IPC and the in-view toggle buttons all share one state machine.
Singleton {
  id: root

  // "fullscreen" | "mini" — persisted in Settings.data.appLauncher.mode
  readonly property string mode: Settings.data.appLauncher.mode

  property bool fullscreenOpen: false
  property var fullscreenScreen: null
  property bool miniOpen: false
  property var miniScreen: null

  // Both views live for the whole session (their layer surfaces persist). Keep
  // one model per mode and screen: on multi-monitor setups view construction
  // order is not stable, so a single last-registered model is not safe.
  property var fullscreenModels: ({})
  property var miniModels: ({})
  readonly property var activeModel: {
    const activeScreen = fullscreenOpen ? fullscreenScreen : (miniOpen ? miniScreen : null);
    const models = fullscreenOpen ? fullscreenModels : miniModels;
    return activeScreen && activeScreen.name ? models[activeScreen.name] || null : null;
  }
  property var _pendingSearch: null

  readonly property bool anyOpen: fullscreenOpen || miniOpen

  signal opened
  signal closed

  // ---- state queries ----

  function isOpen(screen) {
    if (!screen)
      return false;
    // Compare by name — Variants delegates can hold a ShellScreen the
    // compositor replaced, so object identity is unreliable.
    if (fullscreenOpen && fullscreenScreen?.name === screen.name)
      return true;
    if (miniOpen && miniScreen?.name === screen.name)
      return true;
    return false;
  }

  function isOpenOnAnyScreen() {
    return anyOpen;
  }

  function modelForScreen(screen) {
    if (!screen)
      return null;
    if (fullscreenOpen && fullscreenScreen?.name === screen.name)
      return fullscreenModels[screen.name] || null;
    if (miniOpen && miniScreen?.name === screen.name)
      return miniModels[screen.name] || null;
    return null;
  }

  // ---- state transitions ----

  function open(screen) {
    openWithSearch(screen, "");
  }

  function openWithSearch(screen, searchText) {
    if (!screen)
      return;

    if (isOpen(screen)) {
      if (searchText && activeModel)
        activeModel.setSearchText(searchText);
      return;
    }

    closeAll();

    if (mode === "mini") {
      miniScreen = screen;
      miniOpen = true;
    } else {
      fullscreenScreen = screen;
      fullscreenOpen = true;
    }

    // An empty seed must not clobber the model — when
    // appLauncher.clearSearchOnClose is off the kept text IS the state.
    if (searchText) {
      _pendingSearch = {
        "text": searchText
      };
      takePendingSearch();
    }
    opened();
  }

  function toggle(screen) {
    if (isOpen(screen)) {
      close(screen);
    } else {
      open(screen);
    }
  }

  function close(screen) {
    if (screen && !isOpen(screen))
      return;
    const wasOpen = anyOpen;
    closeAll();
    if (wasOpen)
      closed();
  }

  function closeAll() {
    fullscreenOpen = false;
    fullscreenScreen = null;
    miniOpen = false;
    miniScreen = null;
    _pendingSearch = null;
  }

  // ---- model handshake ----

  // Called by a view when its LauncherModel exists; applies the primed search.
  function registerModel(viewMode, screen, model) {
    if (!screen || !screen.name || !model)
      return;

    const models = viewMode === "mini" ? miniModels : fullscreenModels;
    if (models[screen.name] === model) {
      takePendingSearch();
      return;
    }

    const nextModels = Object.assign({}, models);
    nextModels[screen.name] = model;
    if (viewMode === "mini")
      miniModels = nextModels;
    else
      fullscreenModels = nextModels;
    takePendingSearch();
  }

  function unregisterModel(viewMode, screen, model) {
    if (!screen || !screen.name)
      return;

    const models = viewMode === "mini" ? miniModels : fullscreenModels;
    if (models[screen.name] !== model)
      return;

    const nextModels = Object.assign({}, models);
    delete nextModels[screen.name];
    if (viewMode === "mini")
      miniModels = nextModels;
    else
      fullscreenModels = nextModels;
  }

  function takePendingSearch() {
    const pending = _pendingSearch;
    // Don't consume pending until the target model exists — the view may
    // register a beat after openWithSearch primed the search.
    if (!pending || !activeModel)
      return;
    _pendingSearch = null;
    activeModel.setSearchText(pending.text);
  }

  // Switch mode (persisted) — used by the toggle buttons inside both views.
  // Upstream swaps the live window when the launcher is open
  // (gxde-launcher launchersys.cpp:238-246); do the same and carry the search
  // text across so a mid-search switch doesn't lose the query.
  function setMode(newMode) {
    if (newMode !== "fullscreen" && newMode !== "mini")
      return;
    if (Settings.data.appLauncher.mode === newMode)
      return;

    const carryText = activeModel ? activeModel.searchText : "";
    const screen = miniOpen ? miniScreen : fullscreenScreen;

    Settings.data.appLauncher.mode = newMode;

    if (!screen)
      return;

    closeAll();
    if (newMode === "mini") {
      miniScreen = screen;
      miniOpen = true;
    } else {
      fullscreenScreen = screen;
      fullscreenOpen = true;
    }
    if (carryText) {
      _pendingSearch = {
        "text": carryText
      };
      takePendingSearch();
    }
    opened();
  }

  // Both targets open shell UI while a launcher surface still holds an
  // Exclusive keyboard grab — close the launcher first or the new controls
  // cannot take input (gxde-launcher hides the frame for the same reason).
  function showSessionMenu(screen) {
    close(screen);
    const panel = PanelService.getPanel("sessionMenuPanel", screen);
    if (panel)
      panel.toggle();
  }

  // The launcher's settings entry opens the control center's all-settings
  // page — the module grid is the settings home (DESIGN §3.5.3), not a
  // deep link into the launcher module the user is already looking at.
  function showSettings(screen) {
    close(screen);
    SettingsPanelService.openHome(screen);
  }
}

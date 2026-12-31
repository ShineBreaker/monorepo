import Nosd.Core 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import qs.Commons
import qs.Modules.Panels.Settings
import qs.Modules.Panels.Settings.Tabs
import qs.Modules.Panels.Settings.Tabs.About
import qs.Modules.Panels.Settings.Tabs.Audio
import qs.Modules.Panels.Settings.Tabs.ColorScheme
import qs.Modules.Panels.Settings.Tabs.Connections
import qs.Modules.Panels.Settings.Tabs.ControlCenter
import qs.Modules.Panels.Settings.Tabs.Display
import qs.Modules.Panels.Settings.Tabs.Dock
import qs.Modules.Panels.Settings.Tabs.Hooks
import qs.Modules.Panels.Settings.Tabs.Idle
import qs.Modules.Panels.Settings.Tabs.Launcher
import qs.Modules.Panels.Settings.Tabs.LockScreen
import qs.Modules.Panels.Settings.Tabs.Notifications
import qs.Modules.Panels.Settings.Tabs.Osd
import qs.Modules.Panels.Settings.Tabs.Region
import qs.Modules.Panels.Settings.Tabs.SessionMenu
import qs.Modules.Panels.Settings.Tabs.SystemMonitor
import qs.Modules.Panels.Settings.Tabs.UserInterface
import qs.Modules.Panels.Settings.Tabs.Wallpaper
import qs.Services.Networking
import qs.Services.UI
import qs.Widgets

/**
* SettingsModuleView - a DDE settings module inside the control center frame
* (DESIGN §3.5.3–3.5.4).
*
* Two columns: a 56 px icon rail (module icons, spacing 20, hover white@0.2,
* selected white@0.3, radiusItem, left-pointing tooltip) and a 352 px content
* column. The content stacks the module's settings tabs; each tab's sub-tabs are
* laid out as SettingsGroups on one scrollable page (NTabBar.groupMode +
* NTabView.stacked) instead of a horizontal pill strip.
*
* The rail and the module mapping live in ControlCenterModules, so the home
* grid, the rail and `settings openTab` routing stay in sync.
*
* `backRequested` fires when the content header's back button is pressed.
*/
Item {
  id: root
  objectName: "SettingsModuleView"

  // The highlighted module: rail selection and scroll target. Owners push via
  // openModuleAt; the view never writes an outside binding (see panel/window).
  property var module: null
  // 352 in the frame, 640 in the centered window (DESIGN §3.5.3).
  property real contentWidth: Style.settingsModuleContentWidth

  signal backRequested

  readonly property var modules: ControlCenterModules.modules.filter(m => ControlCenterModules.isVisible(m))

  // ---- 二级页 (DESIGN §3.5.3): NNextPageRow entries push a Component here;
  // the current content slides left while the page slides in from the right
  // (motionPanel, opacity follows travel). Header title shows the top page.
  property var _pageStack: []
  readonly property bool subPageOpen: _pageStack.length > 0
  readonly property string title: subPageOpen ? _pageStack[_pageStack.length - 1].title : I18n.tr("control-center.all-settings")

  function _topHost() {
    return subPageOpen ? _pageStack[_pageStack.length - 1].host : contentScroll;
  }

  function pushPage(title, component, properties) {
    if (!component) {
      Logger.w("SettingsModule", "pushPage: no component for", title);
      return;
    }
    var host = _subPageHost.createObject(pageLayer, {
                                           "pageComponent": component,
                                           "pageProperties": properties || ({})
                                         });
    if (!host) {
      Logger.e("SettingsModule", "pushPage: failed to create page", title);
      return;
    }
    var prev = _topHost();
    // Park off the right edge instantly, then arm the Behavior so the
    // slide to 0 animates (a second write would otherwise merge into the
    // first and the page would never travel).
    host.x = pageLayer.width;
    host._animateX = true;
    _pageStack = _pageStack.concat([
                                     {
                                       "title": title,
                                       "host": host
                                     }
                                   ]);
    if (prev !== contentScroll) {
      prev.enabled = false;
      prev.x = -prev.width;
    }
    host.x = 0;
  }

  function popPage() {
    if (!subPageOpen)
      return;
    var top = _pageStack[_pageStack.length - 1];
    _pageStack = _pageStack.slice(0, _pageStack.length - 1);
    var below = _topHost();
    if (below !== contentScroll) {
      below.enabled = true;
      below.x = 0;
    }
    top.host.closing = true;
    top.host.x = top.host.width;
    top.host.destroy(Style.motionPanel + 80);
  }

  // Instant unwind for navigation (rail click, deep link, module reload).
  function _popAllPages() {
    var stack = _pageStack;
    _pageStack = [];
    for (var i = 0; i < stack.length; i++) {
      stack[i].host.closing = true;
      stack[i].host.destroy();
    }
  }

  // Module visibility can change live (bluetooth adapter); indices shift, so
  // drop lazy state and reload around the current module.
  onModulesChanged: {
    _popAllPages();
    root._loadedMap = ({});
    root._pendingSnap = null;
    root._neighborsRequested = false;
    snapQuietTimer.stop();
    idleFillTimer.stop();
    const i = moduleIndex(module);
    if (i >= 0)
      _ensureLoaded(i);
  }

  implicitWidth: Style.settingsRailWidth + root.contentWidth
  implicitHeight: sectionsColumn.implicitHeight

  // ---- staged tab loading (DESIGN §3.5.3 perf): the target module loads
  // first, then its neighbours, and only then does the rest fill in on idle
  // outward from the target (below-first: loading above the viewport shifts
  // content down); unloaded tabs keep an estimated-height placeholder so
  // headers stay put.
  property bool _neighborsRequested: false
  property var _loadedMap: ({})
  property double _openStamp: 0
  property int _targetSec: -1
  // Fill order, rebuilt around every navigation target.
  property var _fillQueue: []

  Timer {
    id: idleFillTimer
    interval: 80
    repeat: true
    onTriggered: root._fillNext()
  }

  function _markLoaded(idx) {
    if (idx < 0 || idx >= modules.length || root._loadedMap[idx] === true)
      return;
    const m = Object.assign({}, root._loadedMap);
    m[idx] = true;
    root._loadedMap = m;
  }

  function _ensureLoaded(idx) {
    _markLoaded(idx);
    _rebuildFillQueue(idx);
  }

  function _sectionReady(idx) {
    if (idx < 0 || idx >= modules.length)
      return true;
    const t = sectionsRepeater.itemAt(idx);
    return !!(t && t.tabsReady && t.tabsReady());
  }

  function _hasUnloaded() {
    for (var i = 0; i < modules.length; i++) {
      if (root._loadedMap[i] !== true)
        return true;
    }
    return false;
  }

  // Order module indices by distance from the navigation target so the
  // viewport neighbourhood settles first.
  function _rebuildFillQueue(center) {
    const c = (center >= 0 && center < modules.length) ? center : 0;
    const order = [];
    for (var i = 0; i < modules.length; i++)
      order.push(i);
    order.sort((a, b) => {
      const d = Math.abs(a - c) - Math.abs(b - c);
      if (d !== 0)
        return d;
      if ((a > c) !== (b > c))
        return (a > c) ? -1 : 1;
      return a - b;
    });
    root._fillQueue = order;
  }

  function _tabActive(mIdx) {
    return root._loadedMap[mIdx] === true;
  }

  function _fillNext() {
    // Keep only one background module incubating at a time. Marking every
    // module in quick succession used to fill the async Loader queue; a
    // later navigation target that was already active then sat behind the
    // whole backlog for seconds.
    for (var a = 0; a < modules.length; a++) {
      if (root._loadedMap[a] === true && !_sectionReady(a))
        return;
    }
    const q = root._fillQueue;
    for (var k = 0; k < q.length; k++) {
      const qi = q[k];
      if (qi >= 0 && qi < modules.length && root._loadedMap[qi] !== true) {
        _markLoaded(qi);
        return;
      }
    }
    for (var i = 0; i < modules.length; i++) {
      if (root._loadedMap[i] !== true) {
        _markLoaded(i);
        return;
      }
    }
    idleFillTimer.stop();
    // NOTE: do NOT drop _pendingSnap here — flags are set but asynchronous
    // instantiation may still be in flight; the snap clears once the target
    // and everything above it are really Ready (see _onTabLoaded).
  }

  // ---- programmatic scroll (nav click / routing) ----
  property bool _programmatic: false
  // Re-snap target while lazy tabs still load: {sec, tab}. Cleared on user
  // scroll, or once the target section and everything above it are Ready
  // (only then is the target Y final).
  property var _pendingSnap: null
  property bool _snapLogged: false
  // True while we set contentY ourselves (re-snap): keeps onContentYChanged
  // from mistaking our own writes for user scrolls.
  property bool _snapping: false

  NAnim {
    id: scrollAnim
    // target is assigned lazily in _scrollToY: contentScroll is declared
    // later in this file, so a declarative binding here risks evaluating
    // before its contentItem exists.
    property: "contentY"
    duration: Style.motionSettingsScroll
    curve: "swift"
    onFinished: {
      root._programmatic = false;
      root._settleSnap();
    }
  }

  function _cancelProgrammatic() {
    if (scrollAnim.running)
      scrollAnim.stop();
    root._programmatic = false;
    root._pendingSnap = null;
    snapQuietTimer.stop();
  }

  // User scroll → highlight the first module whose header top sits at/below
  // the viewport top (settingswidget.cpp:342-380). Runs on every contentY
  // change so the rail tracks the scroll in real time; the current module is
  // kept while its section still intersects the viewport (same hysteresis as
  // the C++ early-return). Deviation: past the last header the C++ falls back
  // to the first activable module; here the last visible section stays
  // highlighted instead of jumping to the top.
  // `_syncModuleToScroll` below is also called from the flickable's
  // onContentYChanged — no debounce: a delayed sync makes the rail visibly
  // lag the content the user is dragging.

  // Final alignment: fires after a quiet period with no tab loads (covers
  // late shifts like font-driven height changes that arrive after every
  // Loader already reported Ready). Re-armed by openModuleAt and every load.
  Timer {
    id: snapQuietTimer
    interval: 1500
    repeat: false
    onTriggered: {
      root._resnapToTarget();
      root._pendingSnap = null;
      // Snap is done — reconcile the rail with where content actually
      // landed so a drag during the snap window can't strand the accent.
      root._syncModuleToScroll();
    }
  }

  function _syncModuleToScroll() {
    if (root._programmatic || modules.length === 0)
      return;
    const f = _flickable();
    if (!f)
      return;
    const top = f.contentY;
    const cur = moduleIndex(module);
    if (cur >= 0) {
      const s = sectionsRepeater.itemAt(cur);
      if (s && s.y < top + f.height && s.y + s.height > top)
        return;
    }
    var first = -1;
    for (var i = 0; i < modules.length; i++) {
      const it = sectionsRepeater.itemAt(i);
      if (!it)
        continue;
      if (it.y >= top - 1) {
        first = i;
        break;
      }
    }
    if (first < 0) {
      for (var j = modules.length - 1; j >= 0; j--) {
        const jt = sectionsRepeater.itemAt(j);
        if (jt && jt.y < top + f.height) {
          first = j;
          break;
        }
      }
      if (first < 0)
        return;
    }
    if (modules[first] !== module)
      module = modules[first];
  }

  function _flickable() {
    return contentScroll.contentItem;
  }

  function _clampY(y) {
    const f = _flickable();
    if (!f)
      return 0;
    return Math.max(0, Math.min(y, Math.max(0, f.contentHeight - f.height)));
  }

  // Y of a module header / tab slot inside the scroll content.
  function _sectionY(i) {
    const s = sectionsRepeater.itemAt(i);
    return s ? s.y : 0;
  }

  // j = tab-slot index inside the module; inner = sub-group index inside
  // that tab's stacked NTabView (-1 = slot top).
  function _tabSlotY(i, j, inner) {
    const s = sectionsRepeater.itemAt(i);
    if (!s || typeof s.tabSlotY !== "function")
      return _sectionY(i);
    var y = s.tabSlotY(j);
    if (inner > 0 && typeof s.innerSlotY === "function")
      y += s.innerSlotY(j, inner);
    return s.y + y;
  }

  function _scrollToY(y, animated) {
    const f = _flickable();
    if (!f)
      return;
    y = _clampY(y);
    scrollAnim.stop();
    if (animated && Style.motionSettingsScroll > 0 && Math.abs(f.contentY - y) > 1) {
      root._programmatic = true;
      scrollAnim.target = f;
      scrollAnim.to = y;
      scrollAnim.start();
    } else {
      root._programmatic = false;
      root._snapping = true;
      f.contentY = y;
      root._snapping = false;
    }
  }

  function _scrollToSection(i, subTab, inner, animated) {
    var tab = (subTab === undefined || subTab === null) ? -1 : subTab;
    var innerIdx = (inner === undefined || inner === null) ? -1 : inner;
    // Slot 0 with no inner group == "the module": keep its header in view.
    const y = (tab > 0 || innerIdx > 0) ? _tabSlotY(i, tab, innerIdx) : _sectionY(i);
    root._pendingSnap = {
      "sec": i,
      "tab": tab,
      "inner": innerIdx
    };
    _scrollToY(y, animated);
    // Already fully loaded (e.g. reopening): settle immediately.
    _onTabLoaded(i);
  }

  // Called by every tab Loader when it finishes: while a snap target is
  // pending, keep its header stable as heights above or below it still change.
  // The snap is cleared only by user scroll, a new open, module changes, or
  // the quiet timer — never by load bookkeeping: any late height shift
  // (placeholder estimate taller than the real tab collapses contentHeight,
  // Flickable clamps contentY down) must still find the target waiting.
  function _onTabLoaded(secIdx) {
    // Open-latency probe, independent of the re-snap lifecycle.
    if (root._targetSec >= 0 && Math.abs(secIdx - root._targetSec) <= 1) {
      const targetReady = _sectionReady(root._targetSec);
      if (secIdx === root._targetSec && targetReady && !root._snapLogged) {
        root._snapLogged = true;
        Logger.i("SettingsModule", "all-settings open: target ready in", (Date.now() - root._openStamp) + "ms");
      }
      // Only pad the remaining modules once the target is usable: Qt runs
      // asynchronous Loader incubators LIFO, so starting the idle fill first
      // made the target (activated earliest) instantiate last.
      if (targetReady) {
        if (!root._neighborsRequested) {
          root._neighborsRequested = true;
          _markLoaded(root._targetSec - 1);
          _markLoaded(root._targetSec + 1);
        }
        let neighborsReady = true;
        for (let k = root._targetSec - 1; k <= root._targetSec + 1; k++) {
          if (k >= 0 && k < modules.length && !_sectionReady(k)) {
            neighborsReady = false;
            break;
          }
        }
        if (neighborsReady && !idleFillTimer.running && root._hasUnloaded())
          idleFillTimer.start();
      }
    }
    const snap = root._pendingSnap;
    if (!snap)
      return;
    snapQuietTimer.restart();
    _resnapToTarget();
  }

  // Move contentY onto the pending target when it drifted off by more
  // than a pixel, either direction. Called after loads and when the scroll
  // animation settles.
  function _resnapToTarget() {
    const snap = root._pendingSnap;
    if (!snap)
      return;
    const inner = snap.inner ?? -1;
    const y = _clampY((snap.tab > 0 || inner > 0) ? _tabSlotY(snap.sec, snap.tab, inner) : _sectionY(snap.sec));
    if (scrollAnim.running) {
      scrollAnim.to = y;
      return;
    }
    const f = _flickable();
    if (f && Math.abs(f.contentY - y) > 1) {
      root._snapping = true;
      f.contentY = y;
      root._snapping = false;
    }
  }

  // Settle check after the scroll animation ends: loads that finished
  // mid-flight may have moved the target since `to` was computed.
  function _settleSnap() {
    if (root._pendingSnap)
      _resnapToTarget();
  }

  function selectModule(mod) {
    openModuleAt(mod, -1);
  }

  function searchResultClicked(entry) {
    const t = ControlCenterModules.targetForTab(entry.tab, entry.subTab);
    if (t)
      openModuleAt(t.module, t.slot, t.inner, false);
    searchInput.text = "";
  }

  // External entry point for routing (panel openModule, window navigateTo)
  // and in-page navigation (rail clicks, keyboard, search results):
  // highlight + scroll to the module header, to a tab section when
  // subTab >= 0, and to a stacked sub-group inside that tab when inner > 0.
  // Routing passes animated=false so a freshly opened page lands directly
  // on the target; only in-page navigation plays the scroll animation.
  function openModuleAt(mod, subTab, inner, animated) {
    if (!mod)
      return;
    // Any navigation abandons a pushed 二级页 — the target is in the base page.
    _popAllPages();
    const idx = moduleIndex(mod);
    if (idx < 0)
      return;
    root._openStamp = Date.now();
    root._snapLogged = false;
    root._targetSec = idx;
    root._neighborsRequested = false;
    module = modules[idx];
    idleFillTimer.stop();
    _ensureLoaded(idx);
    snapQuietTimer.start();
    Qt.callLater(() => _scrollToSection(idx, subTab, inner, animated !== false));
  }

  // modelData reaching delegates may be a QVariant-wrapped copy (Repeater
  // converts JS-object models), so identity can fail; compare by id.
  function moduleIndex(mod) {
    if (!mod)
      return -1;
    for (var i = 0; i < modules.length; i++) {
      if (modules[i] === mod || modules[i].id === mod.id)
        return i;
    }
    return -1;
  }

  function selectNextModule() {
    const i = moduleIndex(module);
    if (i >= 0 && i + 1 < modules.length)
      openModuleAt(modules[i + 1], -1);
  }

  // Tab enum -> Loader component (shared by every module section).
  function _tabComponent(tab) {
    switch (tab) {
    case SettingsPanel.Tab.About:
      return aboutTab;
      // NOTE: Tab.Advanced has no owning module anymore (ControlCenterModules
      // maps no tab to it — the 高级 module now hosts only HooksTab; the old
      // overflow page's contents moved to 任务栏/个性化). The enum item itself
      // stays: ordinals are persisted (search index) and IPCService still
      // references it.
    case SettingsPanel.Tab.Audio:
      return audioTab;
      // NOTE: Tab.Bar has no owning module (no ControlCenterModules entry maps
      // it) and no BarTab component exists — the only producer is the IPC
      // `settings openTab bar` shim, which targetForTab already rejects. The
      // enum item itself stays: ordinals are persisted (search index) and
      // Services/Control/IPCService.qml still references it.
    case SettingsPanel.Tab.ColorScheme:
      return colorSchemeTab;
    case SettingsPanel.Tab.LockScreen:
      return lockScreenTab;
    case SettingsPanel.Tab.ControlCenter:
      return controlCenterTab;
    case SettingsPanel.Tab.DesktopWidgets:
      return desktopWidgetsTab;
    case SettingsPanel.Tab.OSD:
      return osdTab;
    case SettingsPanel.Tab.Display:
      return displayTab;
    case SettingsPanel.Tab.Dock:
      return dockTab;
    case SettingsPanel.Tab.General:
      return generalTab;
    case SettingsPanel.Tab.Hooks:
      return hooksTab;
    case SettingsPanel.Tab.Idle:
      return idleTab;
    case SettingsPanel.Tab.Launcher:
      return launcherTab;
    case SettingsPanel.Tab.Location:
      return regionTab;
    case SettingsPanel.Tab.Connections:
      return connectionsTab;
    case SettingsPanel.Tab.Notifications:
      return notificationsTab;
    case SettingsPanel.Tab.SessionMenu:
      return sessionMenuTab;
    case SettingsPanel.Tab.System:
      return systemMonitorTab;
    case SettingsPanel.Tab.UserInterface:
      return userInterfaceTab;
    case SettingsPanel.Tab.Wallpaper:
      return wallpaperTab;
    }
    return aboutTab;
  }

  function selectPreviousModule() {
    const i = moduleIndex(module);
    if (i > 0)
      openModuleAt(modules[i - 1], -1);
  }

  // Keyboard scrolling for the standalone panel/window surfaces
  // (SettingsPanel's SmartPanel keymap delegates here).
  function scrollBy(dy) {
    const f = _flickable();
    if (f)
      _scrollToY(_clampY(f.contentY + dy), true);
  }

  function scrollDown() {
    scrollBy(Style.margin2L * 4);
  }

  function scrollUp() {
    scrollBy(-Style.margin2L * 4);
  }

  function scrollPageDown() {
    scrollBy(contentScroll.height * 0.8);
  }

  function scrollPageUp() {
    scrollBy(-contentScroll.height * 0.8);
  }

  // Search field state + result selection for the panel's Up/Down keys.
  readonly property alias searchText: searchInput.text
  property var searchResultsModel: []
  property int _searchRequestSeq: 0

  function updateSearchResults() {
    const text = searchInput.text.trim();
    const seq = ++root._searchRequestSeq;
    if (text === "" || !NosdCore.connected) {
      root.searchResultsModel = [];
      return;
    }
    NosdCore.call("search.settings", {
      "query": text,
      "locale": I18n.langCode,
      "limit": 50
    }, function (ok, result, error) {
      if (seq !== root._searchRequestSeq)
        return;
      if (!ok) {
        Logger.w("SettingsModule", "search.settings failed: " + (error || "unknown error"));
        root.searchResultsModel = [];
        return;
      }
      root.searchResultsModel = (result && result.items) ? result.items : [];
    });
  }

  Connections {
    target: NosdCore
    function onConnectedChanged() {
      if (NosdCore.connected)
        root.updateSearchResults();
    }
  }

  Connections {
    target: I18n
    function onLanguageChanged(newLanguage) {
      root.updateSearchResults();
    }
  }

  function searchSelectNext() {
    searchResults.incrementCurrentIndex();
  }

  function searchSelectPrevious() {
    searchResults.decrementCurrentIndex();
  }

  // Sub-tabs of a tab are shown as SettingsGroups on one scrollable page
  // (DESIGN §3.5.3): find the tab's NTabBar / NTabView by objectName and flip
  // both into group mode. objectName lookup keeps tab files untouched.
  function _applyGroupMode(tabItem, onlyGroup) {
    if (!tabItem)
      return;
    const bar = _findByObjectName(tabItem, "NTabBar");
    const view = _findByObjectName(tabItem, "NTabView");
    if (bar)
      bar.groupMode = true;
    if (view) {
      view.onlyGroup = (onlyGroup === undefined || onlyGroup === null) ? -1 : onlyGroup;
      view.stacked = true;
    }
  }

  function _findByObjectName(item, name) {
    if (!item || !item.children)
      return null;
    for (var i = 0; i < item.children.length; i++) {
      const child = item.children[i];
      if (child.objectName === name)
        return child;
      const found = _findByObjectName(child, name);
      if (found)
        return found;
    }
    return null;
  }

  RowLayout {
    anchors.fill: parent
    spacing: 0

    // ---------------- left rail (56 px) ----------------
    Rectangle {
      Layout.preferredWidth: Style.settingsRailWidth
      Layout.fillHeight: true
      color: "transparent"

      NScrollView {
        id: railScroll
        anchors.fill: parent
        anchors.topMargin: Style.marginS
        anchors.bottomMargin: Style.marginS
        horizontalPolicy: ScrollBar.AlwaysOff
        verticalPolicy: ScrollBar.AsNeeded
        reserveScrollbarSpace: false
        ScrollBar.vertical.visible: false
        // The flickable must never grab presses: a real mouse jitters a few
        // pixels during a click, the flickable interprets it as a drag start
        // and eats the click. Wheel scrolling still works: NScrollView's
        // overlay MouseArea scrolls imperatively.
        flickableInteractive: false

        Column {
          width: parent.width
          spacing: 0

          // Button group stays vertically centred; spacers collapse when
          // the buttons overflow (navigationbar.cpp: centralLayout stretches).
          Item {
            width: 1
            height: Math.max(0, (railScroll.height - railButtons.height) / 2)
          }

          Column {
            id: railButtons
            width: parent.width
            spacing: Style.settingsRailSpacing

            Repeater {
              model: root.modules

              delegate: Item {
                id: railDelegate
                objectName: "settingsRailItem"
                required property var modelData
                required property int index

                readonly property bool selected: root.module !== null && modelData !== null && root.module.id === modelData.id
                // Theme symbolic first, bundled Papirus floor (the dimmed
                // state comes from railArt.opacity, matching the NIcon
                // fallback's dim ladder).
                readonly property string ddeArt: ControlCenterModules.navIconUrl(modelData)

                width: Style.settingsRailWidth
                height: Style.settingsModuleHeadIcon + 2 * Style.settingsRailButtonPadV

                // The whole 56 px column cell is clickable (the visible tile
                // is narrower); the side insets must not be dead zones.
                MouseArea {
                  id: railArea
                  anchors.fill: parent
                  hoverEnabled: true
                  cursorShape: Qt.PointingHandCursor
                  onEntered: TooltipService.show(railDelegate, ControlCenterModules.tr(modelData.label), "left")
                  onExited: TooltipService.hide()
                  onClicked: root.selectModule(modelData)
                }

                Rectangle {
                  anchors.centerIn: parent
                  width: Style.settingsRailWidth - 2 * Style.settingsRailButtonMarginH
                  height: parent.height
                  radius: Style.radiusRow
                  color: {
                    if (railArea.containsMouse)
                      return Colors.overlay("strong");
                    if (selected)
                      return Colors.overlay("checked");
                    return "transparent";
                  }

                  NSymbolicImage {
                    id: railArt
                    anchors.centerIn: parent
                    width: Style.settingsModuleHeadIcon
                    height: Style.settingsModuleHeadIcon
                    sourceSize.width: Math.round(Style.settingsModuleHeadIcon * Style.uiScaleRatio)
                    sourceSize.height: Math.round(Style.settingsModuleHeadIcon * Style.uiScaleRatio)
                    source: ddeArt
                    visible: ddeArt !== "" && status !== Image.Error
                    smooth: true
                    // Same dim ladder as the NIcon fallback below: on-shell
                    // ink, 0.4 on the dark frame / 0.6 on the light frame.
                    color: Colors.onShell
                    opacity: selected ? 1.0 : (Colors.shellIsDark ? Style.settingsRailIconDim : 0.6)
                  }

                  NIcon {
                    anchors.centerIn: parent
                    icon: modelData.icon
                    // Same size as the DDE artwork box (module head fallback
                    // uses this too) so the rail column reads uniform.
                    pointSize: Style.settingsModuleHeadIcon
                    applyUiScale: false
                    visible: !railArt.visible
                    // Unselected rail glyph is dimmed on-shell ink — the DDE
                    // spec is white@0.4 on the dark frame; on a light frame
                    // the same alpha is applied to #303030 with a bit more
                    // weight (0.6) so the icon survives on the light rail.
                    color: selected ? Colors.onShell : Qt.alpha(Colors.onShell, Colors.shellIsDark ? Style.settingsRailIconDim : 0.6)
                  }
                }
              }
            }
          }

          Item {
            width: 1
            height: Math.max(0, (railScroll.height - railButtons.height) / 2)
          }
        }
      }
    }

    // ---------------- content (352 px in the frame, 640 in the window) ----------------
    Item {
      Layout.preferredWidth: root.contentWidth
      Layout.fillHeight: true
      clip: true

      ColumnLayout {
        id: contentLayout
        anchors.fill: parent
        spacing: 0

        // Header: flat back button at the column edge, title centred across
        // the column (the DDE titleLayout pulls its right edge in by the
        // back button's width so AlignCenter lands mid-column), separator
        // 15 px below (contentwidget.cpp:87-98, DESIGN §3.5.3).
        Item {
          Layout.fillWidth: true
          Layout.topMargin: Style.settingsContentInset
          Layout.rightMargin: Style.settingsContentInset
          Layout.preferredHeight: Style.settingsModuleHeadIcon

          NIconButton {
            id: backButton
            objectName: "settingsBack"
            anchors.left: parent.left
            anchors.verticalCenter: parent.verticalCenter
            icon: "chevron-left"
            // Flat 24×24 arrow — BackButton is a DImageButton with no tile
            // (backbutton.cpp); a press tints the glyph accent.
            baseSize: Style.settingsModuleHeadIcon
            colorBg: "transparent"
            colorBgHover: "transparent"
            colorFg: Colors.onShellSecondary
            colorFgHover: Colors.onShell
            tooltipText: I18n.tr("common.back")
            onClicked: root.subPageOpen ? root.popPage() : root.backRequested()
          }

          NText {
            anchors.left: backButton.right
            anchors.right: parent.right
            anchors.rightMargin: backButton.width
            anchors.verticalCenter: parent.verticalCenter
            horizontalAlignment: Text.AlignHCenter
            text: root.title
            // ContentTitle: 14 px, weight 500 (dark.qss:92-96).
            pointSize: Style.fontSizeTitle
            font.weight: Style.fontWeightMedium
            color: Colors.onShell
            elide: Text.ElideRight
          }
        }

        Rectangle {
          Layout.fillWidth: true
          Layout.preferredHeight: Style.borderS
          Layout.rightMargin: Style.settingsContentInset
          Layout.topMargin: Style.settingsModuleSeparatorGap
          color: Colors.separator
        }

        // Search (DESIGN §3.5.4 input: height 30, bg field, radiusItem, focus
        // 1 px accent). Noctalia's search index has no DDE counterpart; the
        // field lives in the module view so every mode keeps working.
        NTextInput {
          id: searchInput
          objectName: "settingsSearchField"
          inputItem.objectName: "settingsSearchInput"
          inputIconName: "search"
          inputIconColor: Colors.onShellSecondary
          placeholderText: I18n.tr("settings.search-placeholder")
          showClearButton: true
          Layout.fillWidth: true
          Layout.rightMargin: Style.settingsContentInset
          Layout.topMargin: Style.marginS
          Layout.bottomMargin: Style.marginS
          Layout.preferredHeight: Style.settingsFieldHeight
          // The search index only covers the base page — hide it on 二级页.
          visible: !root.subPageOpen
          onTextChanged: root.updateSearchResults()
          onAccepted: {
            if (searchResults.count > 0)
              searchResults.selectFirst();
          }
        }
        // All visible modules stacked in one scroll area (DESIGN §3.5.3): every
        // module opens with its header, then its tabs as groups. The scroll
        // shares its cell with pageLayer so a pushed 二级页 slides in over the
        // same rect while the base page slides out left (motionPanel).
        Item {
          id: pageArea
          Layout.fillWidth: true
          Layout.fillHeight: true
          // Content column insets (0, 8, 8, 0): rows flush with the column's
          // left edge, 8 px short of the frame edge on the right; the scroll
          // tail padding lives inside sectionsColumn.
          Layout.rightMargin: Style.settingsContentInset
          clip: true

          NScrollView {
            id: contentScroll
            objectName: "settingsContentScroll"
            // Not anchored: x carries the slide-out (anchors would own it).
            width: pageArea.width
            height: pageArea.height
            x: root.subPageOpen ? -width : 0
            opacity: 1 - Math.abs(x) / Math.max(1, width)
            visible: opacity > 0
            enabled: !root.subPageOpen

            Behavior on x {
              NAnim {
                duration: Style.motionPage
                curve: "out"
              }
            }

            horizontalPolicy: ScrollBar.AlwaysOff
            verticalPolicy: ScrollBar.AsNeeded
            reserveScrollbarSpace: false
            // Two content children (the column and the wheel overlay below),
            // so ScrollView cannot infer the content size: say it.
            contentWidth: availableWidth
            contentHeight: sectionsColumn.height

            // User scroll cancels programmatic scroll + pending re-snap and
            // re-syncs the rail highlight on every step so the accent follows
            // the scroll live (settingswidget.cpp:342-380).
            // NOTE: contentY also changes when Flickable auto-clamps after the
            // content above shrinks (placeholder estimate taller than the real
            // tab). That is NOT user intent, so the snap must survive it — the
            // pending target is dropped only on explicit drag/flick/wheel, and
            // while a snap is in flight the highlight stays on its target
            // instead of chasing transient layout noise.
            Connections {
              target: contentScroll.contentItem
              function onDraggingChanged() {
                if (contentScroll.contentItem.dragging)
                  root._cancelProgrammatic();
              }
              function onFlickingChanged() {
                if (contentScroll.contentItem.flicking)
                  root._cancelProgrammatic();
              }
              function onContentYChanged() {
                if (root._programmatic || root._snapping || root._pendingSnap)
                  return;
                root._syncModuleToScroll();
              }
              // Any height shift (late font/image/layout polish that arrives with
              // no Loader event) moves the pending target: re-snap while the user
              // is not dragging. This is what finally closes shrink-clamp drift.
              function onContentHeightChanged() {
                const f = contentScroll.contentItem;
                if (!root._pendingSnap || !f || f.dragging || f.flicking)
                  return;
                root._resnapToTarget();
              }
            }

            Column {
              id: sectionsColumn
              width: parent.width
              // Module stack (settingswidget.cpp:82-84): 30 px between
              // sections, a 10 px spacer on top (10+30=40 px top inset) and
              // a 20 px spacer at the tail.
              spacing: Style.settingsModuleSpacing

              Item {
                width: 1
                height: Style.settingsModuleTopInset
              }

              Repeater {
                id: sectionsRepeater
                model: root.modules

                delegate: Column {
                  required property var modelData
                  required property int index
                  readonly property var sectionModule: modelData
                  readonly property int sectionIndex: index
                  // Theme symbolic / bundled nav art; "" → Tabler.
                  readonly property string headArt: ControlCenterModules.navIconUrl(sectionModule)
                  width: sectionsColumn.width
                  // Head → first group: modulewidget.cpp:145.
                  spacing: Style.settingsModuleHeadSpacing

                  // Y of a tab slot for subTab scrolling.
                  function tabSlotY(j) {
                    const t = tabsRepeater.itemAt(j);
                    return t ? t.y : 0;
                  }
                  // Y of stacked sub-group `inner` inside tab slot `j`, relative
                  // to the slot top (0 when the tab has no stacked view).
                  function innerSlotY(j, inner) {
                    const t = tabsRepeater.itemAt(j);
                    const view = t ? t.stackedView() : null;
                    if (!view)
                      return 0;
                    // A slot filtered to a single group IS the module's whole
                    // content: land on the module header, not one head below it.
                    if (view.onlyGroup >= 0)
                      return -tabSlotY(j);
                    return view.groupOffset(inner);
                  }
                  // Every tab slot loaded?
                  function tabsReady() {
                    for (var k = 0; k < tabsRepeater.count; k++) {
                      const t = tabsRepeater.itemAt(k);
                      if (!t || !t.tabReady())
                        return false;
                    }
                    return true;
                  }

                  // Module header: left 11, 24 icon, large white title,
                  // 5 px vertical padding (modulewidget.cpp).
                  Item {
                    width: parent.width
                    height: Style.settingsModuleHeadIcon + 2 * Style.settingsModuleHeadPadV
                    Row {
                      anchors.left: parent.left
                      anchors.leftMargin: Style.settingsModuleHeadLeft
                      anchors.verticalCenter: parent.verticalCenter
                      spacing: Style.marginS
                      NSymbolicImage {
                        id: headArtImage
                        anchors.verticalCenter: parent.verticalCenter
                        width: Style.settingsModuleHeadIcon
                        height: Style.settingsModuleHeadIcon
                        sourceSize.width: Math.round(Style.settingsModuleHeadIcon * Style.uiScaleRatio)
                        sourceSize.height: Math.round(Style.settingsModuleHeadIcon * Style.uiScaleRatio)
                        source: headArt
                        visible: headArt !== "" && status !== Image.Error
                        smooth: true
                        color: Colors.onShell
                      }
                      NIcon {
                        anchors.verticalCenter: parent.verticalCenter
                        icon: sectionModule.icon
                        pointSize: Style.settingsModuleHeadIcon
                        applyUiScale: false
                        visible: !headArtImage.visible
                        color: Colors.onShell
                      }
                      NText {
                        anchors.verticalCenter: parent.verticalCenter
                        text: ControlCenterModules.tr(sectionModule.label)
                        pointSize: Style.fontSizeXL
                        color: Colors.onShell
                      }
                    }
                  }

                  Repeater {
                    id: tabsRepeater
                    model: sectionModule.tabs ?? [sectionModule]

                    delegate: Item {
                      id: tabSlot
                      required property var modelData
                      required property int index
                      width: sectionsColumn.width
                      // The loaded item only reports its real height once the
                      // tab's stacked NTabView has collected its pages (its
                      // _initializeItems runs one turn after incubation); before
                      // that the item reads a collapsed mid-layout height. Keep
                      // the estimate and hide the content until then so the
                      // column swaps estimate->real in a single step.
                      property bool _contentReady: false
                      implicitHeight: (_contentReady && tabLoader.item) ? tabLoader.item.implicitHeight : Style.settingsTabEstimateHeight

                      function tabReady() {
                        return _contentReady;
                      }
                      // The tab's internal NTabView once loaded (null before /
                      // when the component has none). Used for inner sub-group
                      // scroll targets.
                      function stackedView() {
                        return tabLoader.item ? root._findByObjectName(tabLoader.item, "NTabView") : null;
                      }

                      Connections {
                        id: readyConn
                        // Bound in tabLoader.onLoaded. The default target is
                        // the parent slot, which has no initialized signal.
                        target: null
                        enabled: false
                        function onInitializedChanged() {
                          if (readyConn.target && readyConn.target.initialized) {
                            tabSlot._contentReady = true;
                            readyConn.enabled = false;
                            root._onTabLoaded(sectionIndex);
                          }
                        }
                      }

                      Loader {
                        id: tabLoader
                        width: parent.width
                        asynchronous: true
                        active: root._tabActive(sectionIndex)
                        sourceComponent: root._tabComponent(modelData.tab)
                        visible: tabSlot._contentReady

                        onActiveChanged: {
                          if (!active) {
                            tabSlot._contentReady = false;
                            readyConn.enabled = false;
                            readyConn.target = null;
                          }
                        }

                        onLoaded: {
                          if (item === null)
                            return;
                          root._applyGroupMode(item, modelData.subTab ?? -1);
                          const view = root._findByObjectName(item, "NTabView");
                          if (!view || view.initialized) {
                            tabSlot._contentReady = true;
                          } else {
                            readyConn.target = view;
                            readyConn.enabled = true;
                          }
                          // NOTE: no currentSubTabIndex preselect — tab files have no
                          // such property (the old line only ever errored); subTab
                          // routing scrolls to the tab section instead.
                          root._onTabLoaded(sectionIndex);
                        }
                      }
                    }
                  }
                }
              }

              Item {
                width: 1
                height: Style.settingsModuleBottomInset
              }
            }

            // Wheel takeover: NScrollView consumes the event for smooth
            // scrolling; this overlay only cancels our programmatic state —
            // it never accepts, so the event keeps propagating untouched.
            // accepted=false is required, not default: an onWheel that leaves
            // accepted alone stops delivery to the items below under niri.
            // Item-level wheelEvent, not WheelHandler: PointerHandler wheel
            // delivery is dead on the nosdshell-background layer surface under
            // niri (see NListView). Declared after the content column so it is
            // consulted first.
            MouseArea {
              anchors.fill: parent
              acceptedButtons: Qt.NoButton
              onWheel: wheel => {
                root._cancelProgrammatic();
                wheel.accepted = false;
              }
            }
          }

          // Pushed 二级页 hosts land here (pushPage); same rect as the
          // base scroll so the slide pair shares the cell.
          Item {
            id: pageLayer
            anchors.fill: parent
            clip: true
          }
        }
      }

      // Search-result popup. Sibling of contentLayout, not a child of the
      // fixed-height field: pointer delivery walks "child contains point" down
      // the tree, so anything painted past the field's own rect can never take
      // a press no matter the z — the scroll view underneath wins every time.
      // Anchored under searchField so it floats above the module scroll view;
      // popupShell keeps the overlay-tinted rows legible over the glass content.
      Rectangle {
        id: searchPopup
        objectName: "settingsSearchPopup"
        x: searchInput.x
        y: searchInput.y + searchInput.height + Style.marginXS
        width: searchInput.width
        height: Math.min(searchResults.contentHeight, Style.controlCenterWidth)
        visible: searchResults.count > 0 && searchInput.text.trim() !== "" && !root.subPageOpen
        radius: Style.radiusPopup
        color: Colors.popupPage
        border.color: Colors.borderShell
        border.width: Style.borderS
        clip: true

        ListView {
          id: searchResults
          anchors.fill: parent
          clip: true
          // Explicit highlight kept under the delegates — Qt's default highlight
          // item sits above row 0 and swallows its clicks
          highlight: Rectangle {
            color: Colors.overlay("checked")
            radius: Style.radiusRow
            z: -1
          }
          highlightMoveDuration: Style.animationFast
          model: root.searchResultsModel.filter(function (entry) {
            return SettingsSearchUi.isEntryVisible(entry);
          })

          // Up/Down + Enter from the field: first result selected by default
          onCountChanged: {
            if (count > 0 && currentIndex < 0)
              currentIndex = 0;
          }

          function selectFirst() {
            if (currentItem)
              searchResultClicked(currentItem.entry);
          }

          delegate: NDccRow {
            required property var modelData
            required property int index
            readonly property var entry: modelData
            width: searchResults.width
            height: Style.detailRowHeight
            clickable: true
            onHoveredChanged: {
              if (hovered)
                searchResults.currentIndex = index;
            }
            onClicked: searchResultClicked(entry)

            NText {
              Layout.fillWidth: true
              Layout.alignment: Qt.AlignVCenter
              text: I18n.tr(entry.labelKey)
              pointSize: Style.fontSizeBody
              color: Colors.onShell
              elide: Text.ElideRight
            }
          }
        }
      }
    }
  }

  Component {
    id: aboutTab
    AboutTab {}
  }
  Component {
    id: audioTab
    AudioTab {}
  }
  Component {
    id: colorSchemeTab
    ColorSchemeTab {}
  }
  Component {
    id: lockScreenTab
    LockScreenTab {}
  }
  Component {
    id: controlCenterTab
    ControlCenterTab {}
  }
  Component {
    id: desktopWidgetsTab
    DesktopWidgetsTab {}
  }
  Component {
    id: osdTab
    OsdTab {}
  }
  Component {
    id: displayTab
    DisplayTab {}
  }
  Component {
    id: dockTab
    DockTab {}
  }
  Component {
    id: generalTab
    GeneralTab {}
  }
  Component {
    id: hooksTab
    HooksTab {}
  }
  Component {
    id: idleTab
    IdleTab {}
  }
  Component {
    id: launcherTab
    LauncherTab {}
  }
  Component {
    id: regionTab
    RegionTab {}
  }
  Component {
    id: connectionsTab
    ConnectionsTab {}
  }
  Component {
    id: notificationsTab
    NotificationsTab {}
  }
  Component {
    id: sessionMenuTab
    SessionMenuTab {}
  }
  Component {
    id: systemMonitorTab
    SystemMonitorTab {}
  }
  Component {
    id: userInterfaceTab
    UserInterfaceTab {}
  }
  Component {
    id: wallpaperTab
    WallpaperTab {}
  }

  // Host for a pushed 二级页: a scroll view holding the caller's Component.
  // x is driven imperatively by pushPage/popPage (no binding); opacity
  // follows travel per DESIGN §3.5.3.
  Component {
    id: _subPageHost

    Item {
      id: pageHost

      property Component pageComponent: null
      property var pageProperties: ({})
      property bool closing: false

      width: pageLayer.width
      height: pageLayer.height
      clip: true
      enabled: !closing
      opacity: 1 - Math.abs(x) / Math.max(1, width)
      visible: opacity > 0

      objectName: "settingsSubpage"
      // Placement writes before _animateX flips are instant (the push parks
      // the page off the right edge first, then animates it to 0).
      property bool _animateX: false
      Behavior on x {
        enabled: pageHost._animateX
        NAnim {
          duration: Style.motionPage
          curve: "out"
        }
      }

      NScrollView {
        id: pageScroll
        anchors.fill: parent
        horizontalPolicy: ScrollBar.AlwaysOff
        verticalPolicy: ScrollBar.AsNeeded
        reserveScrollbarSpace: false
      }

      Component.onCompleted: {
        if (!pageHost.pageComponent)
          return;
        // contentItem is the internal Flickable: parenting the page to it (it
        // auto-reparents into its own content item) is what makes it scroll.
        var content = pageHost.pageComponent.createObject(pageScroll.contentItem, pageHost.pageProperties);
        if (content === null) {
          Logger.e("SettingsModule", "sub-page failed to instantiate");
          return;
        }
        content.width = Qt.binding(() => pageScroll.width);
      }
    }
  }

  // No creation-time preload: opening the control center home page must not
  // instantiate every settings tab behind the scenes. openModuleAt loads the
  // target; _onTabLoaded then pulls in its neighbours and starts the idle fill.
}

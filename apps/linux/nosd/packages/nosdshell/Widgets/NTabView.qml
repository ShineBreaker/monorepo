import QtQuick
import QtQuick.Layouts
import qs.Commons

Item {
  id: root
  objectName: "NTabView"

  property int currentIndex: 0

  // DDE settings mode (DESIGN §3.5.3): every sub-tab is visible at once as its
  // own SettingsGroup, stacked vertically on one scrollable page. Switching to
  // a hidden sub-tab scrolls it into view instead of playing a slide transition.
  property bool stacked: false

  // Titles of the stacked groups, read from the sibling NTabBar in group mode.
  // The bar collapses itself in that mode, so it is the only place the labels
  // still live; NTabBar has no other way to reach a sibling view.
  property var stackTitles: []

  // A stacked view may stand for just one slice of its tab: a settings module
  // whose entry declares `subTab` owns only that group (e.g. the bluetooth
  // module owns Connections' group 1), so sibling groups must not render under
  // the foreign module header. -1 stacks every page.
  property int onlyGroup: -1

  // Private
  property int previousIndex: 0
  property bool initialized: false
  property var tabBar: null
  property bool animating: false
  property real animatingHeight: 0
  property real transitionGap: Style.marginXL
  // Page switch (DESIGN §1.7 motionPage, "out")
  property real transitionTime: Style.motionPage
  property list<Item> contentItems: []

  default property alias content: container.data

  clip: true
  Layout.fillWidth: true

  // A head is only drawn when the bar can name every page one-to-one. The head
  // is a mid-level section label (sub-tab name — no DDE counterpart): unlike
  // the group's own NDccHead, which is a row INSIDE its block, this bare label
  // stands marginS off its rows, while the 15 px group spacing lands between
  // the previous group's last row and this head — both handled by
  // _stackedOffset.
  readonly property bool stackHeads: stacked && stackTitles.length === contentItems.length && contentItems.length > 0
  readonly property real stackHeadHeight: stackHeads ? Style.settingsHeadHeight + Style.marginS : 0

  // Content-item indices taking part in the stack. With onlyGroup the view
  // owns a single slice; otherwise every page is a group — except pages whose
  // sub-tab title is hidden (a feature switch hides its settings, including
  // the stacked group; NTabBar.groupIndexShown reads the button's live
  // visibility so this is recomputed when a feature switch changes).
  property var _groups: []

  // During animation, use max height to prevent clipping. Otherwise use current item height.
  implicitHeight: {
    if (animating)
      return animatingHeight;
    if (!stacked)
      return contentItems[currentIndex] ? contentItems[currentIndex].implicitHeight : 0;
    let h = 0;
    for (let k = 0; k < _groups.length; k++) {
      const i = _groups[k];
      h += contentItems[i].implicitHeight + root.stackHeadHeight + (k > 0 ? Style.settingsGroupSpacing : 0);
    }
    return h;
  }

  Item {
    id: container
    anchors.fill: parent
  }

  // One SettingsHead per stacked page, offset the same way the pages are. It
  // lives outside `container` so the page list stays exactly the children the
  // default property put there.
  Item {
    id: headLayer
    anchors.fill: parent

    Repeater {
      model: root.stacked ? root._groups : []

      delegate: NHeader {
        required property int modelData

        x: 0
        y: root._stackedOffset(modelData)
        width: root.width
        label: root.stackTitles[modelData] ?? ""
        visible: root.stackHeads
      }
    }
  }

  // Set the visible tab to idx without triggering a slide animation.
  // Call this BEFORE the bound currentIndex changes so that
  // onCurrentIndexChanged sees previousIndex === currentIndex and skips.
  function setIndexWithoutAnimation(idx) {
    fromXAnim.stop();
    fromOpacityAnim.stop();
    toXAnim.stop();
    toOpacityAnim.stop();
    animating = false;
    previousIndex = idx;
    for (let i = 0; i < contentItems.length; i++) {
      if (stacked || i === idx) {
        contentItems[i].x = 0;
        contentItems[i].visible = true;
        contentItems[i].opacity = 1.0;
      } else {
        contentItems[i].x = root.width;
        contentItems[i].visible = false;
        contentItems[i].opacity = 1.0;
      }
    }
  }

  // Deferred: children walks during async incubation can crash in the QV4 GC.
  // Use a Timer signal instead of passing a QML method through callLater: the
  // signal handler keeps the component's lexical method context intact.
  Timer {
    id: initializeTimer
    interval: 0
    repeat: false
    onTriggered: _initializeItems()
  }

  Component.onCompleted: initializeTimer.start()

  // Position every sub-tab so they stack vertically. Each y is a binding so the
  // stack re-flows when an earlier page changes height.
  function _recomputeGroups() {
    if (contentItems.length === 0) {
      _groups = [];
      return;
    }
    if (onlyGroup >= 0 && onlyGroup < contentItems.length) {
      _groups = [onlyGroup];
      return;
    }
    const bar = tabBar || _findTabBar();
    const all = [];
    for (let i = 0; i < contentItems.length; i++) {
      if (!bar || bar.groupIndexShown(i))
        all.push(i);
    }
    _groups = all;
  }

  function _layoutStacked() {
    _recomputeGroups();
    for (let i = 0; i < contentItems.length; i++) {
      const child = contentItems[i];
      child.y = Qt.binding(() => root._stackedOffset(i) + root.stackHeadHeight);
      // Bound (not imperative): a hidden sub-tab drops its stacked group live.
      child.visible = Qt.binding(() => root._groups.indexOf(i) >= 0);
    }
  }

  // Between groups the spacing must land ABOVE the next head — heads are the
  // visual separators, so butt-joining them to the previous group's last row
  // is what made stacked pages read as one cramped block.
  function _stackedOffset(index) {
    let off = 0;
    for (const j of root._groups) {
      if (j >= index)
        break;
      off += (contentItems[j] ? contentItems[j].implicitHeight : 0) + root.stackHeadHeight + Style.settingsGroupSpacing;
    }
    return off;
  }

  // Y of stacked group `index`'s head inside this view; 0 when not stacked.
  // SettingsModuleView uses it to scroll to a sub-group (search/IPC routing).
  function groupOffset(index) {
    return stacked ? _stackedOffset(index) : 0;
  }

  // Pick up the sub-tab titles from the sibling NTabBar. Both live in the same
  // tab component, so the lookup stops one level up.
  function _syncStackTitles() {
    const bar = _findTabBar();
    root.stackTitles = (bar && bar.groupMode === true) ? bar.groupTitles() : [];
  }

  function _findTabBar() {
    const p = parent;
    if (!p || !p.children)
      return null;
    for (let i = 0; i < p.children.length; i++) {
      const child = p.children[i];
      if (child && child.objectName === "NTabBar")
        return child;
    }
    return null;
  }

  function _initializeItems() {
    tabBar = _findTabBar();
    contentItems = [];
    for (let i = 0; i < container.children.length; i++) {
      const child = container.children[i];
      contentItems.push(child);
      child.width = Qt.binding(() => root.width);

      if (i === currentIndex) {
        child.x = 0;
        child.visible = true;
      } else {
        child.x = root.width;
        child.visible = false;
      }
    }
    _recomputeGroups();
    if (stacked) {
      setIndexWithoutAnimation(currentIndex);
      _layoutStacked();
    }
    initialized = true;
  }

  onStackedChanged: {
    _syncStackTitles();
    _recomputeGroups();
    if (!initialized)
      return;
    if (stacked) {
      setIndexWithoutAnimation(currentIndex);
      _layoutStacked();
    }
  }

  onOnlyGroupChanged: {
    _recomputeGroups();
    if (initialized && stacked)
      _layoutStacked();
  }

  // groupTitles() copies button text into a JS array. A live language
  // switch updates I18n.tr bindings, but not that snapshot, so stacked
  // section heads stayed in the previous language until a restart.
  Connections {
    target: tabBar
    function onVisibilityRevisionChanged() {
      root._recomputeGroups();
      if (root.initialized && root.stacked)
        root._layoutStacked();
    }
  }

  Connections {
    target: I18n
    function onLanguageChanged() {
      root._syncStackTitles();
    }
    function onTranslationsLoaded() {
      root._syncStackTitles();
    }
  }

  onCurrentIndexChanged: {
    if (stacked)
      _syncStackTitles();
    if (!initialized || contentItems.length === 0)
      return;
    if (stacked)
      return;
    if (previousIndex === currentIndex)
      return;

    _animateTransition(previousIndex, currentIndex);
    previousIndex = currentIndex;
  }

  function _animateTransition(fromIdx, toIdx) {
    // Stop any running animations
    fromXAnim.stop();
    fromOpacityAnim.stop();
    toXAnim.stop();
    toOpacityAnim.stop();

    // Reset all items to clean state (except target)
    for (let i = 0; i < contentItems.length; i++) {
      if (i !== toIdx) {
        contentItems[i].visible = false;
        contentItems[i].opacity = 1.0;
      }
    }

    const fromItem = contentItems[fromIdx];
    const toItem = contentItems[toIdx];
    const slideLeft = toIdx > fromIdx;

    // Set height to max of both items during animation
    const fromHeight = fromItem ? fromItem.implicitHeight : 0;
    const toHeight = toItem ? toItem.implicitHeight : 0;
    animatingHeight = Math.max(fromHeight, toHeight);
    animating = true;

    // Position outgoing item and make visible for animation
    if (fromItem) {
      fromItem.visible = true;
      fromItem.x = 0;
      fromItem.opacity = 1.0;
    }

    // Position incoming item off-screen (with gap) and set initial opacity
    if (toItem) {
      toItem.visible = true;
      toItem.x = slideLeft ? root.width + transitionGap : -root.width - transitionGap;
      toItem.opacity = 0.0;
    }

    // Animate both items together (with gap)
    if (fromItem) {
      fromXAnim.target = fromItem;
      fromXAnim.to = slideLeft ? -root.width - transitionGap : root.width + transitionGap;
      fromOpacityAnim.target = fromItem;
      fromXAnim.start();
      fromOpacityAnim.start();
    }

    if (toItem) {
      toXAnim.target = toItem;
      toOpacityAnim.target = toItem;
      toXAnim.start();
      toOpacityAnim.start();
    }
  }

  NAnim {
    id: fromXAnim
    property: "x"
    duration: root.transitionTime
    curve: "out"
    onFinished: {
      if (target && target !== contentItems[currentIndex]) {
        target.visible = false;
        target.opacity = 1.0;
      }
      animating = false;
    }
  }

  NAnim {
    id: fromOpacityAnim
    property: "opacity"
    to: 0.25
    duration: root.transitionTime
    curve: "out"
  }

  NAnim {
    id: toXAnim
    property: "x"
    to: 0
    duration: root.transitionTime
    curve: "out"
  }

  NAnim {
    id: toOpacityAnim
    property: "opacity"
    to: 1.0
    duration: root.transitionTime
    curve: "out"
  }
}

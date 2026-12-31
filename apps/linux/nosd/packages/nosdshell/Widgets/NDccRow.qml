import QtQuick
import QtQuick.Layouts
import qs.Commons
import qs.Widgets

/**
* NDccRow - the DDE SettingsItem row container (DESIGN §3.5.4).
*
* Background `overlay("strong")`, `overlay("checked")` while an interactive row
* is hovered, a 2 px Colors.alert border in the error state. Rows are at least
* 36 px tall but grow for a description or a slider groove; horizontal padding
* is 20, vertical 10.
*
* Outer corners are automatic: a row is the group's head when the nearest
* visible sibling above it is not a dcc row (or there is none), and its tail
* when the same holds below. That mirrors SettingsGroup::updateHeadTail()
* (settingsgroup.cpp:172-192), which only walks visible items.
*
* The scan is imperative and deferred, not a binding: Repeater delegates are
* incubated asynchronously, so a sibling can be reparented (which re-fires the
* `_siblings` binding) while its own `isDccRow` binding has not evaluated yet —
* a declarative scan then records `last = true` on the previous row and never
* self-heals. Instead `_updateHeadTail()` runs one event-loop turn after each
* trigger; every row also asks its siblings to rescan when it completes, so
* the last delegate of a batch settles the whole run.
*
* An explicit isFirst/isLast override still wins over the automatic scan.
*
* Use it as the root of a control, or drop plain content into it. Set
* `interactive: false` for a read-only row and `error: true` for the alert
* border.
*/
Rectangle {
  id: root

  // Rows recognise each other through this marker. A plain row is not one: it
  // has no chrome, so it also ends the run of rows above it.
  readonly property bool isDccRow: !root.plain

  default property alias content: contentRow.data

  // Forwarded so a control can keep declaring `spacing` on its root the way it
  // did when the root was a RowLayout.
  property alias spacing: contentRow.spacing

  property bool interactive: true
  property bool error: false
  // Active outline while a row is dragged/moved (keeps the checked tint).
  property bool active: false
  // Plain mode drops the row chrome entirely (no fill, no padding, no minimum
  // height). Controls set this when they have no label to show, so a bare
  // switch or combo still looks like it always did.
  property bool plain: false
  // Rows that are clickable in their own right install a click area. Controls
  // whose content already handles clicks (switch, combo, slider) leave this
  // false so the content keeps its input.
  property bool clickable: false
  // Hover can be driven from the outside when the control already owns a
  // MouseArea covering the whole row (NCheckbox).
  property bool hovered: false
  // Manual corner overrides: win over the automatic scan when set.
  property bool isFirst: false
  property bool isLast: false

  // Row metrics overrides — the standard row reads settingsRowHeight /
  // settingsRowPaddingH / settingsRowPaddingV; the group's in-block head row
  // (NDccHead) is 24 high with a 10 px right inset instead.
  property int minRowHeight: Style.settingsRowHeight
  property int paddingRight: Style.settingsRowPaddingH
  property int paddingV: Style.settingsRowPaddingV

  signal clicked

  // DDE's SettingsGroup is a QVBoxLayout, so every item in it is stretched to
  // the group width (settingsgroup.cpp:46-47). Rows do the same; a bare control
  // keeps its content width so a switch in a dock popup does not stretch. A
  // caller can still pin a labelled row with `Layout.fillWidth: false`.
  Layout.fillWidth: !root.plain

  // A row is stretched by its container (DDE's SettingsItem is a QFrame in a
  // QVBoxLayout and never drives the group's width), so the implicit width is
  // only a hint. Cap it at one content width: a long description would
  // otherwise widen the enclosing scroll column past the module view and push
  // the row's right-hand control off screen.
  implicitHeight: plain ? contentRow.implicitHeight : Math.max(root.minRowHeight, contentRow.implicitHeight + root.paddingV * 2)
  implicitWidth: Math.min(contentRow.implicitWidth, Style.settingsRowContentMaxWidth) + (plain ? 0 : Style.settingsRowPaddingH * 2)

  color: rowColor
  border.color: root.error ? Colors.alert : (root.active ? Colors.borderShell : "transparent")
  border.width: root.error ? Style.borderM : (root.active ? Style.borderS : 0)

  readonly property color rowColor: {
    if (root.plain)
      return "transparent";
    if (!root.enabled)
      return Colors.overlay("idle");
    if ((root.hovered || root.active) && root.interactive && !root.error)
      return Colors.overlay("checked");
    return Colors.overlay("strong");
  }

  // Only the head row's top corners and the tail row's bottom corners are
  // rounded; rows in between stay square so the 1 px gaps read as separators
  // (common.qss: SettingsItem[isHead=true] / [isTail=true]).
  readonly property bool headRow: root.plain ? false : (root.isFirst || root._autoIsFirst)
  readonly property bool tailRow: root.plain ? false : (root.isLast || root._autoIsLast)

  topLeftRadius: headRow ? Style.radiusItem : 0
  topRightRadius: headRow ? Style.radiusItem : 0
  bottomLeftRadius: tailRow ? Style.radiusItem : 0
  bottomRightRadius: tailRow ? Style.radiusItem : 0

  // Row content, inset by the standard row padding. A RowLayout so simple rows
  // can drop children in directly; controls that stack their title over a
  // control nest a ColumnLayout inside.
  RowLayout {
    id: contentRow
    anchors.fill: parent
    anchors.leftMargin: root.plain ? 0 : Style.settingsRowPaddingH
    anchors.rightMargin: root.plain ? 0 : root.paddingRight
    anchors.topMargin: root.plain ? 0 : root.paddingV
    anchors.bottomMargin: root.plain ? 0 : root.paddingV
    spacing: Style.marginM
  }

  // A passive hover handler rather than a MouseArea: the row's own children
  // (switch, combo, slider) own their clicks, and a MouseArea covering the
  // whole row would swallow them.
  HoverHandler {
    id: rowHover
    enabled: root.interactive
    onHoveredChanged: root.hovered = hovered
  }

  // Only rows that are clickable in their own right (e.g. NCheckbox)
  // get a click area; the rest let their content handle input.
  MouseArea {
    anchors.fill: parent
    visible: root.clickable
    enabled: root.clickable && root.interactive
    hoverEnabled: true
    cursorShape: root.interactive ? Qt.PointingHandCursor : Qt.ArrowCursor
    onEntered: root.hovered = true
    onExited: root.hovered = false
    onClicked: root.clicked()
  }

  // ---- automatic head/tail detection -------------------------------------
  // Results are plain properties fed by _updateHeadTail() (see the header
  // comment): a binding would evaluate mid-incubation and stick.
  property bool _autoIsFirst: true
  property bool _autoIsLast: true

  // Plain rows never draw group corners (headRow/tailRow force false), so
  // they skip the sibling bookkeeping entirely. Large flat lists (Wi-Fi,
  // Bluetooth) otherwise paid O(n^2) scans and deferred callbacks on open.
  readonly property var _siblings: root.plain ? null : (parent ? parent.children : null)
  readonly property int _index: {
    if (root.plain)
      return -1;
    const kids = root._siblings;
    if (!kids)
      return -1;
    for (let i = 0; i < kids.length; i++) {
      if (kids[i] === root)
        return i;
    }
    return -1;
  }

  // Reads every sibling's visible/isDccRow state so a hidden/shown/plain row
  // refires the scan — _siblings alone only changes on reparent. The string
  // keeps every bit distinct (no hash collisions), and including isDccRow
  // also covers async incubation: a sibling created with a default plain
  // value notifies here when its real binding evaluates, so earlier rows
  // self-heal without an O(n^2) completion callback storm.
  readonly property string _visSig: {
    if (root.plain)
      return "";
    const kids = root._siblings;
    if (!kids)
      return "";
    let sig = "";
    for (let i = 0; i < kids.length; i++) {
      const sibling = kids[i];
      if (!sibling) {
        sig += "-;";
        continue;
      }
      sig += (sibling.visible !== false ? "v" : "h") + (sibling.isDccRow === true ? "r" : "p") + ";";
    }
    return sig;
  }

  on_SiblingsChanged: {
    if (!root.plain)
      Qt.callLater(_updateHeadTail);
  }
  on_VisSigChanged: {
    if (!root.plain)
      Qt.callLater(_updateHeadTail);
  }
  Component.onCompleted: {
    if (root.plain)
      return;
    Qt.callLater(_updateHeadTail);
  }

  function _updateHeadTail() {
    if (root.plain) {
      _autoIsFirst = true;
      _autoIsLast = true;
      return;
    }
    const kids = root._siblings;
    const idx = root._index;
    if (!kids || idx < 0) {
      _autoIsFirst = true;
      _autoIsLast = true;
      return;
    }
    let first = true;
    for (let i = idx - 1; i >= 0; i--) {
      const sibling = kids[i];
      if (sibling && sibling.visible !== false) {
        first = sibling.isDccRow !== true;
        break;
      }
    }
    let last = true;
    for (let i = idx + 1; i < kids.length; i++) {
      const sibling = kids[i];
      if (sibling && sibling.visible !== false) {
        last = sibling.isDccRow !== true;
        break;
      }
    }
    _autoIsFirst = first;
    _autoIsLast = last;
  }
}

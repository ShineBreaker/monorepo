import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import Quickshell.Wayland
import qs.Commons
import qs.Services.UI
import qs.Widgets

PopupWindow {
  id: root

  property ShellScreen screen

  property var trayItem: null
  property var anchorItem: null
  property real anchorX
  property real anchorY
  property bool isSubMenu: false
  property string widgetSection: ""
  property int widgetIndex: -1

  // Edge of the surface hosting the anchor widget: the dock plugins section
  // sits on the taskbar/dock edge; bar sections sit on the bar/status-bar edge
  // (they differ in fashion mode once the status bar is enabled).
  readonly property string hostEdge: widgetSection === "dock" ? Settings.getTaskbarPositionForScreen(root.screen?.name) : Settings.getBarPositionForScreen(root.screen?.name)

  // Derive menu from trayItem (only used for non-submenus)
  readonly property QsMenuHandle menu: isSubMenu ? null : (trayItem ? trayItem.menu : null)

  // Compute if current tray item is pinned
  readonly property bool isPinned: {
    if (!trayItem || widgetSection === "" || widgetIndex < 0)
      return false;
    var widgets = Settings.getBarWidgetsForScreen(root.screen?.name)[widgetSection];
    if (!widgets || widgetIndex >= widgets.length)
      return false;
    var widgetSettings = widgets[widgetIndex];
    if (!widgetSettings || widgetSettings.id !== "Tray")
      return false;
    var pinnedList = widgetSettings.pinned || [];
    const itemName = trayItem.tooltipTitle || trayItem.name || trayItem.id || "";
    for (var i = 0; i < pinnedList.length; i++) {
      if (pinnedList[i] === itemName)
        return true;
    }
    return false;
  }

  readonly property int menuWidth: 220

  // Hoisted menu snapshot so the Repeater maps index keys and delegates
  // resolve live entries from this same array (CODING_STANDARDS "QML 规则").
  readonly property var menuEntries: opener.children ? [...opener.children.values] : []

  readonly property real bodyWidth: menuWidth
  implicitWidth: bodyWidth + 2 * shadowInset

  // Use the content height of the Flickable for implicit height
  readonly property real bodyHeight: Math.min(screen?.height * 0.9, flickable.contentHeight + Style.margin2S)
  implicitHeight: bodyHeight + 2 * shadowInset

  // Room around the body for the popup shadow (DESIGN §1.6); the input
  // region below keeps it click-through.
  readonly property int shadowInset: Style.popupShadowInset
  mask: Region {
    item: reveal
  }

  // When implicitHeight changes (menu content loads), force anchor recalculation
  onImplicitHeightChanged: {
    if (visible && anchorItem) {
      Qt.callLater(() => {
                     anchor.updateAnchor();
                   });
    }
  }

  visible: false
  color: "transparent"

  // Blur only the opaque body — without a client region niri's popups rule
  // blurs the whole surface rect and any transparent margin inside it shows
  // the blurred backdrop as a stray band (NSurfaceRegion, NArrowRect).
  BackgroundEffect.blurRegion: menuBlurRegion.region
  NSurfaceRegion {
    id: menuBlurRegion
    trackedItem: menuBody.bodyItem
    radius: menuBody.radius
    activeWhen: Colors.blurActive
    // The reveal slides the card inside the surface — feed the sentinel the
    // animated distance so the region follows each frame.
    watch: reveal.revealDistance
  }

  anchor.item: anchorItem
  // The window carries a shadowInset margin on every side so the §1.6
  // shadow has room to render; the anchor math above places the body, the
  // window is offset by the inset, and the compositor must not slide or
  // flip it (that would move the body by up to the inset).
  anchor.adjustment: PopupAdjustment.None
  readonly property real _bodyAnchorX: {
    if (anchorItem && screen) {
      let baseX = anchorX;

      // Calculate position relative to current screen
      let menuScreenX;
      if (isSubMenu && anchorItem.Window && anchorItem.Window.window) {
        const posInPopup = anchorItem.mapToItem(null, 0, 0);
        const parentWindow = anchorItem.Window.window;
        const windowXOnScreen = parentWindow.x - screen.x;
        menuScreenX = windowXOnScreen + posInPopup.x + baseX;
      } else {
        const anchorGlobalPos = anchorItem.mapToItem(null, 0, 0);
        const anchorScreenX = anchorGlobalPos.x;
        menuScreenX = anchorScreenX + baseX;
      }

      const menuRight = menuScreenX + bodyWidth;
      const screenRight = screen.width;
      const menuLeft = menuScreenX;

      // Only adjust if menu would clip off screen boundaries
      // Don't adjust if the positioning is intentional (e.g., negative offset for right bar)
      if (menuRight > screenRight && menuLeft < screenRight) {
        // Clipping on right edge - shift left
        const overflow = menuRight - screenRight;
        return baseX - overflow - Style.marginS;
      } else if (menuLeft < 0 && menuRight > 0) {
        // Clipping on left edge - shift right
        return baseX - menuLeft + Style.marginS;
      }

      return baseX;
    }
    return anchorX;
  }
  anchor.rect.x: _bodyAnchorX - shadowInset
  readonly property real _bodyAnchorY: {
    if (anchorItem && screen) {
      const barPosition = root.hostEdge;

      let baseY = anchorY;

      // Only apply bottom bar special positioning if:
      // 1. Not a submenu
      // 2. Bar is at bottom
      // 3. anchorY is not already negative (if negative, it's pre-calculated from drawer)
      const shouldApplyBottomBarLogic = !isSubMenu && barPosition === "bottom" && anchorY >= 0;

      if (shouldApplyBottomBarLogic) {
        // For bottom bar from the bar itself, position menu above the anchor with margin
        baseY = -(bodyHeight + Style.marginS);
      } else if (barPosition === "top" && !isSubMenu && anchorY >= 0) {
        // For a top host surface: position menu below the occupied strip —
        // the dock item strip for dock plugins, the bar height for bar
        // widgets (same distinction the fallback path below already makes).
        baseY = BarService.edgeClearance(root.screen?.name, "top") + Style.marginS;
      }

      // Use a robust way to get screen coordinates
      const posInWindow = anchorItem.mapToItem(null, 0, 0);
      const parentWindow = anchorItem.Window.window;

      // Calculate screen-relative Y of the window
      let windowYOnScreen = (parentWindow && screen) ? (parentWindow.y - screen.y) : 0;

      // If window reported 0 but bar is at bottom, assume it's at screen bottom
      if (windowYOnScreen === 0 && barPosition === "bottom" && screen) {
        windowYOnScreen = screen.height - (parentWindow ? parentWindow.height : BarService.edgeClearance(screen.name, "bottom"));
      }

      // Calculate the screen Y of the menu top
      // Use a small guess for height if bodyHeight is 0 to avoid covering the bar on the first frame
      const effectiveHeight = bodyHeight > 0 ? bodyHeight : 200;
      const effectiveBaseY = shouldApplyBottomBarLogic ? -(effectiveHeight + Style.marginS) : baseY;

      const menuScreenY = windowYOnScreen + posInWindow.y + effectiveBaseY;
      const menuBottom = menuScreenY + (bodyHeight > 0 ? bodyHeight : effectiveHeight);
      const screenHeight = screen ? screen.height : 1080;

      // Adjust the final baseY (the actual value returned to anchor.rect.y)
      let finalBaseY = shouldApplyBottomBarLogic ? -(bodyHeight + Style.marginS) : baseY;

      // Adjust if menu would clip off the bottom
      if (menuBottom > screenHeight) {
        const overflow = menuBottom - screenHeight;
        finalBaseY -= (overflow + Style.marginS);
      }

      // Adjust if menu would clip off the top
      // menuScreenY < 0 means it's above the screen edge
      if (menuScreenY < 0) {
        finalBaseY -= (menuScreenY - Style.marginS);
      }

      return finalBaseY;
    }

    // Fallback if no anchor/screen
    if (isSubMenu) {
      return anchorY;
    }
    // The offset below the anchor is the host surface's thickness — the dock
    // item strip for dock plugins, the bar height for bar widgets.
    return anchorY + (root.hostEdge === "bottom" ? -bodyHeight : BarService.edgeStripThickness(root.screen?.name, root.hostEdge));
  }
  anchor.rect.y: _bodyAnchorY - shadowInset

  function showAt(item, x, y) {
    if (!item) {
      Logger.w("TrayMenu", "anchorItem is undefined, won't show menu.");
      return;
    }

    if (!opener.children || opener.children.values.length === 0) {
      //Logger.w("TrayMenu", "Menu not ready, delaying show")
      Qt.callLater(() => showAt(item, x, y));
      return;
    }

    anchorItem = item;
    anchorX = x;
    anchorY = y;

    // Reopening while the fade-out is still running
    _closing = false;
    hideTimer.stop();

    visible = true;
    forceActiveFocus();

    // Force update after showing.
    Qt.callLater(() => {
                   root.anchor.updateAnchor();
                 });
  }

  // Fade-out before the popup surface unmaps: _closing drives the reveal's
  // exit (the Behavior animates it), the timer then flips visible.
  property bool _closing: false
  Timer {
    id: hideTimer
    interval: Style.motionPopupOut
    onTriggered: {
      root.visible = false;
      root._closing = false;
    }
  }

  function hideMenu() {
    if (_closing)
      return;
    _closing = true;
    hideTimer.restart();

    // Clean up all submenus recursively
    for (var i = 0; i < columnLayout.children.length; i++) {
      const child = columnLayout.children[i];
      if (child?.subMenu) {
        child.subMenu.hideMenu();
        child.subMenu.destroy();
        child.subMenu = null;
      }
    }
  }

  Item {
    anchors.fill: parent
    Keys.onEscapePressed: root.hideMenu()
  }

  QsMenuOpener {
    id: opener
    menu: root.menu
  }

  // Reveal (DESIGN §1.7): background, shadow and menu content fade and
  // slide together along the host surface's edge; submenus fade only.
  NPopupReveal {
    id: reveal
    inset: root.shadowInset

    active: root.visible
    closing: root._closing
    edge: root.isSubMenu ? "" : root.hostEdge

    NArrowRect {
      id: menuBody
      anchors.fill: parent
      radius: Style.radiusPopup
      fillColor: Colors.popupShell
      borderColor: Colors.borderShell
      borderWidth: Style.borderS
      shadow: Style.shadowPopup
    }

    Flickable {
      id: flickable
      x: menuBody.bodyRect.x + Style.marginS
      y: menuBody.bodyRect.y + Style.marginS
      width: menuBody.bodyRect.width - Style.margin2S
      height: menuBody.bodyRect.height - Style.margin2S
      contentHeight: columnLayout.implicitHeight
      interactive: true

      // Use a ColumnLayout to handle menu item arrangement
      ColumnLayout {
        id: columnLayout
        width: flickable.width
        spacing: 0

        Repeater {
          // Model is index keys, not the entries: boxing the JS-array model
          // turns the DBusMenuItem refs into raw pointers (CODING_STANDARDS
          // "QML 规则"). The delegate resolves the live JS entry itself.
          model: root.menuEntries.map((_, i) => i)

          delegate: Rectangle {
            id: entryRow
            readonly property var entry: root.menuEntries[index]

            Layout.preferredWidth: parent.width
            Layout.preferredHeight: {
              if (entry?.isSeparator) {
                return Style.marginS;
              } else {
                // Row height = font height + 8
                const textHeight = text.contentHeight || (Style.fontSizeS * 1.2);
                return textHeight + 8;
              }
            }

            color: "transparent"
            property var subMenu: null

            // Separator: 6px row with the DDE two-line groove (dark over light, inset 4)
            NDivider {
              variant: "ddeGroove"
              visible: entry?.isSeparator ?? false
              anchors.centerIn: parent
              width: parent.width - Style.margin2XS
            }

            Rectangle {
              id: innerRect
              anchors.fill: parent
              color: mouseArea.containsMouse ? Colors.accent : "transparent"
              radius: Style.radiusRow
              visible: !(entry?.isSeparator ?? false)

              RowLayout {
                anchors.fill: parent
                anchors.leftMargin: Style.menuItemPadding
                anchors.rightMargin: Style.menuItemPadding
                spacing: Style.marginS

                // Indicator Container
                Item {
                  visible: (entry?.buttonType ?? QsMenuButtonType.None) !== QsMenuButtonType.None

                  implicitWidth: Math.round(Style.baseWidgetSize * 0.5)
                  implicitHeight: Math.round(Style.baseWidgetSize * 0.5)
                  Layout.alignment: Qt.AlignVCenter

                  // Helper properties
                  readonly property int type: entry?.buttonType ?? QsMenuButtonType.None
                  readonly property bool isRadio: type === QsMenuButtonType.RadioButton
                  readonly property bool isChecked: entry?.checkState === Qt.Checked || (entry?.checked ?? false)

                  // Color Logic — OptionItem style: accent check, white when the row is hovered
                  readonly property color activeColor: mouseArea.containsMouse ? Colors.onPrimary : Colors.accent
                  readonly property color borderColor: activeColor

                  // Checkbox Visuals
                  Rectangle {
                    visible: !parent.isRadio
                    anchors.centerIn: parent
                    width: Math.round(Style.baseWidgetSize * 0.5)
                    height: Math.round(Style.baseWidgetSize * 0.5)
                    radius: Style.radiusRow
                    color: "transparent" // Transparent to match RadioButton style
                    border.color: "transparent"
                    border.width: Style.borderM

                    NIcon {
                      visible: parent.parent.isChecked
                      anchors.centerIn: parent
                      anchors.horizontalCenterOffset: -1
                      icon: "check"
                      color: parent.parent.activeColor
                      pointSize: Math.max(Style.fontSizeXXS, parent.width * 0.6)
                    }
                  }

                  // RadioButton Visuals — accent dot, no ring
                  Rectangle {
                    visible: parent.isRadio
                    anchors.centerIn: parent
                    width: Style.toOdd(Style.baseWidgetSize * 0.5)
                    height: Style.toOdd(Style.baseWidgetSize * 0.5)
                    radius: width / 2
                    color: "transparent"
                    border.color: "transparent"
                    border.width: Style.borderM // Slightly thicker for radio look

                    Rectangle {
                      visible: parent.parent.isChecked
                      anchors.centerIn: parent
                      width: Style.toOdd(parent.width * 0.5)
                      height: Style.toOdd(parent.height * 0.5)
                      radius: width / 2
                      color: parent.parent.activeColor
                    }
                  }
                }

                NText {
                  id: text
                  Layout.fillWidth: true
                  color: (entry?.enabled ?? true) ? (mouseArea.containsMouse ? Colors.onPrimary : Colors.onShell) : Colors.textDisabledDark
                  text: (entry?.text ?? "") !== "" ? entry.text.replace(/[\n\r]+/g, ' ') : "..."
                  pointSize: Style.fontSizeS
                  verticalAlignment: Text.AlignVCenter
                  wrapMode: Text.WordWrap
                }

                Image {
                  Layout.preferredWidth: Style.marginL
                  Layout.preferredHeight: Style.marginL
                  source: entry?.icon ?? ""
                  sourceSize: {
                    const px = Math.ceil(Style.marginL * (Screen.devicePixelRatio || 1));
                    return Qt.size(px, px);
                  }
                  visible: (entry?.icon ?? "") !== ""
                  fillMode: Image.PreserveAspectFit
                }

                NIcon {
                  icon: entry?.hasChildren ? "chevron-right" : ""
                  pointSize: Style.fontSizeXL
                  applyUiScale: false
                  verticalAlignment: Text.AlignVCenter
                  visible: entry?.hasChildren ?? false
                  color: (mouseArea.containsMouse ? Colors.onPrimary : Colors.onShellSecondary)
                }
              }

              MouseArea {
                id: mouseArea
                anchors.fill: parent
                hoverEnabled: true
                enabled: (entry?.enabled ?? true) && !(entry?.isSeparator ?? false) && root.visible
                acceptedButtons: Qt.LeftButton | Qt.RightButton

                onClicked: mouse => {
                             if (entry && !entry.isSeparator) {
                               if (entry.hasChildren) {
                                 // Click on items with children toggles submenu
                                 if (entryRow.subMenu) {
                                   // Close existing submenu
                                   entryRow.subMenu.hideMenu();
                                   entryRow.subMenu.destroy();
                                   entryRow.subMenu = null;
                                 } else {
                                   // Close any other open submenus first
                                   for (var i = 0; i < columnLayout.children.length; i++) {
                                     const sibling = columnLayout.children[i];
                                     if (sibling !== entryRow && sibling.subMenu) {
                                       sibling.subMenu.hideMenu();
                                       sibling.subMenu.destroy();
                                       sibling.subMenu = null;
                                     }
                                   }

                                   // Determine submenu opening direction
                                   let openLeft = false;
                                   const barPosition = root.hostEdge;
                                   const globalPos = entryRow.mapToItem(null, 0, 0);

                                   if (barPosition === "right") {
                                     openLeft = true;
                                   } else if (barPosition === "left") {
                                     openLeft = false;
                                   } else {
                                     openLeft = (root.widgetSection === "right");
                                   }

                                   // Open new submenu
                                   entryRow.subMenu = Qt.createComponent("TrayMenu.qml").createObject(root, {
                                                                                                        "menu": entry,
                                                                                                        "isSubMenu": true,
                                                                                                        "screen": root.screen
                                                                                                      });

                                   if (entryRow.subMenu) {
                                     const overlap = 60;
                                     entryRow.subMenu.anchorItem = entryRow;
                                     entryRow.subMenu.anchorX = openLeft ? -overlap : overlap;
                                     entryRow.subMenu.anchorY = 0;
                                     entryRow.subMenu.visible = true;
                                     // Force anchor update with new position
                                     Qt.callLater(() => {
                                                    entryRow.subMenu.anchor.updateAnchor();
                                                  });
                                   }
                                 }
                               } else {
                                 // Click on regular items triggers them
                                 entry.triggered();
                                 root.hideMenu();

                                 // Close the drawer if it's open
                                 if (root.screen) {
                                   const panel = PanelService.getPanel("trayDrawerPanel", root.screen);
                                   if (panel && panel.visible) {
                                     panel.close();
                                   }
                                 }
                               }
                             }
                           }
              }
            }

            Component.onDestruction: {
              if (subMenu) {
                subMenu.destroy();
                subMenu = null;
              }
            }
          }
        }

        // PIN / UNPIN
        Rectangle {
          visible: {
            if (widgetSection === "" || widgetIndex < 0)
              return false;
            var widgets = Settings.getBarWidgetsForScreen(root.screen?.name)[widgetSection];
            if (!widgets || widgetIndex >= widgets.length)
              return false;
            var widgetSettings = widgets[widgetIndex];
            if (!widgetSettings)
              return false;
            return widgetSettings.drawerEnabled ?? false;
          }
          Layout.preferredWidth: parent.width
          Layout.preferredHeight: Math.round(Style.fontSizeS * 1.33) + 8
          color: pinUnpinMouseArea.containsMouse ? Colors.accent : "transparent"
          radius: Style.radiusRow
          border.color: "transparent"
          border.width: Style.borderS

          RowLayout {
            anchors.fill: parent
            anchors.leftMargin: Style.menuItemPadding
            anchors.rightMargin: Style.menuItemPadding
            spacing: Style.marginS

            NIcon {
              icon: root.isPinned ? "unpin" : "pin"
              pointSize: Style.fontSizeS
              applyUiScale: false
              verticalAlignment: Text.AlignVCenter
              color: pinUnpinMouseArea.containsMouse ? Colors.onPrimary : Colors.accent
            }

            NText {
              Layout.fillWidth: true
              color: pinUnpinMouseArea.containsMouse ? Colors.onPrimary : Colors.accent
              text: root.isPinned ? I18n.tr("panels.bar.tray-unpin-application") : I18n.tr("panels.bar.tray-pin-application")
              pointSize: Style.fontSizeS
              verticalAlignment: Text.AlignVCenter
              elide: Text.ElideRight
            }
          }

          MouseArea {
            id: pinUnpinMouseArea
            anchors.fill: parent
            hoverEnabled: true

            onClicked: {
              if (root.isPinned) {
                root.removeFromPinned();
              } else {
                root.addToPinned();
              }
            }
          }
        }
      }
    }
  }

  function addToPinned() {
    if (!trayItem || widgetSection === "" || widgetIndex < 0) {
      Logger.w("TrayMenu", "Cannot pin: missing tray item or widget info");
      return;
    }
    const itemName = trayItem.tooltipTitle || trayItem.name || trayItem.id || "";
    if (!itemName) {
      Logger.w("TrayMenu", "Cannot pin: tray item has no name");
      return;
    }
    var screenName = root.screen?.name || "";
    var widgets = Settings.getBarWidgetsForScreen(screenName)[widgetSection];
    if (!widgets || widgetIndex >= widgets.length) {
      Logger.w("TrayMenu", "Cannot pin: invalid widget index");
      return;
    }
    var widgetSettings = widgets[widgetIndex];
    if (!widgetSettings || widgetSettings.id !== "Tray") {
      Logger.w("TrayMenu", "Cannot pin: widget is not a Tray widget");
      return;
    }
    var pinnedList = widgetSettings.pinned || [];
    var newPinned = pinnedList.slice();
    newPinned.push(itemName);
    var newSettings = Object.assign({}, widgetSettings);
    newSettings.pinned = newPinned;
    widgets[widgetIndex] = newSettings;

    // Write to the correct location: screen override, dock plugins, or global
    if (Settings.data.dock.mode === "efficient" && widgetSection === "right" && widgetIndex < (Settings.data.dock.plugins || []).length) {
      Settings.setDockPluginSettings(widgetIndex, {
                                       "pinned": newPinned
                                     });
    } else if (Settings.hasScreenOverride(screenName, "widgets")) {
      var overrideWidgets = Settings.getBarWidgetsForScreen(screenName);
      overrideWidgets[widgetSection] = widgets;
      Settings.setScreenOverride(screenName, "widgets", overrideWidgets);
      Settings.saveImmediate();
    } else {
      Settings.data.bar.widgets[widgetSection] = widgets;
      Settings.saveImmediate();
    }

    // Close drawer when pinning (drawer needs to resize)
    if (screen) {
      const panel = PanelService.getPanel("trayDrawerPanel", screen);
      if (panel)
        panel.close();
    }
  }

  function removeFromPinned() {
    if (!trayItem || widgetSection === "" || widgetIndex < 0) {
      Logger.w("TrayMenu", "Cannot unpin: missing tray item or widget info");
      return;
    }
    const itemName = trayItem.tooltipTitle || trayItem.name || trayItem.id || "";
    if (!itemName) {
      Logger.w("TrayMenu", "Cannot unpin: tray item has no name");
      return;
    }
    var screenName = root.screen?.name || "";
    var widgets = Settings.getBarWidgetsForScreen(screenName)[widgetSection];
    if (!widgets || widgetIndex >= widgets.length) {
      Logger.w("TrayMenu", "Cannot unpin: invalid widget index");
      return;
    }
    var widgetSettings = widgets[widgetIndex];
    if (!widgetSettings || widgetSettings.id !== "Tray") {
      Logger.w("TrayMenu", "Cannot unpin: widget is not a Tray widget");
      return;
    }
    var pinnedList = widgetSettings.pinned || [];
    var newPinned = [];
    for (var i = 0; i < pinnedList.length; i++) {
      if (pinnedList[i] !== itemName) {
        newPinned.push(pinnedList[i]);
      }
    }
    var newSettings = Object.assign({}, widgetSettings);
    newSettings.pinned = newPinned;
    widgets[widgetIndex] = newSettings;

    // Write to the correct location: screen override, dock plugins, or global
    if (Settings.data.dock.mode === "efficient" && widgetSection === "right" && widgetIndex < (Settings.data.dock.plugins || []).length) {
      Settings.setDockPluginSettings(widgetIndex, {
                                       "pinned": newPinned
                                     });
    } else if (Settings.hasScreenOverride(screenName, "widgets")) {
      var overrideWidgets = Settings.getBarWidgetsForScreen(screenName);
      overrideWidgets[widgetSection] = widgets;
      Settings.setScreenOverride(screenName, "widgets", overrideWidgets);
      Settings.saveImmediate();
    } else {
      Settings.data.bar.widgets[widgetSection] = widgets;
      Settings.saveImmediate();
    }
  }
}

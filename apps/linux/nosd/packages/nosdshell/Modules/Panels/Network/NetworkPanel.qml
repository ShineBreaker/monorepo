import Nosd.Core 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import "../Settings/Tabs/Connections" as WifiPrefs
import qs.Commons
import qs.Modules.MainScreen
import qs.Modules.Panels.Settings
import qs.Services.Networking
import qs.Services.System
import qs.Services.UI
import qs.Widgets

SmartPanel {
  id: root

  readonly property var networkState: NosdCore.topic("network.state").data
  readonly property bool wifiEnabled: root.networkState.wifiEnabled === true
  readonly property bool wifiAvailable: root.networkState.wifiAvailable === true
  readonly property bool ethernetAvailable: root.networkState.ethernetAvailable === true
  readonly property bool ethernetConnected: root.networkState.ethernetConnected === true
  readonly property bool airplaneModeEnabled: root.networkState.airplaneModeEnabled === true
  readonly property bool scanning: root.networkState.scanning === true
  readonly property string lastError: root.networkState.lastError || ""
  readonly property string connectivity: root.networkState.connectivity || "unknown"
  readonly property int wifiCount: root.networkState.wifiCount || 0
  readonly property var activeWifiDetails: root.networkState.activeWifiDetails ?? ({})
  readonly property string activeWifiIf: root.networkState.activeWifiIf || ""
  readonly property var activeEthernetDetails: root.networkState.activeEthernetDetails ?? ({})
  readonly property string activeEthernetIf: root.networkState.activeEthernetIf || ""
  readonly property var ethernetInterfaces: root.networkState.ethernetInterfaces ?? []
  readonly property var sysstat: NosdCore.topic("sysstat").data
  readonly property real rxSpeed: root.sysstat.rxSpeed || 0
  readonly property real txSpeed: root.sysstat.txSpeed || 0

  NosdSubscription {
    topics: ["network.state", "network.wifi", "sysstat"]
    active: root.effectivelyVisible
  }

  function currentIcon(forceEthernet) {
    return NetworkUi.getIcon(root.networkState, root.wifiCount, forceEthernet);
  }

  function toggleEthernetInfo(ifname) {
    if (root.activeEthernetIf !== ifname) {
      return;
    }
    if (ethernetInfoExpanded) {
      ethernetInfoExpanded = false;
      return;
    }
    ethernetInfoExpanded = true;
    NosdCore.call("network.refresh_details", {
      kind: "ethernet"
    });
  }

  dimsBackground: false

  preferredWidth: Math.round(300 * Style.uiScaleRatio)

  // Info panel collapsed by default, view mode persisted in settings
  // Ethernet details UI state (mirrors Wi‑Fi info behavior)
  property bool ethernetInfoExpanded: false
  property bool ethernetDetailsGrid: Settings.data.network.ethernetDetailsViewMode === "grid"
  property int ipVersion: 4

  // Unified panel view mode: "wifi" | "ethernet" (persisted)
  property string panelViewMode: "wifi"
  property bool panelViewPersistEnabled: false

  onPanelViewModeChanged: {
    // Persist last view (only after restored the initial value)
    if (panelViewPersistEnabled) {
      Settings.data.network.networkPanelView = panelViewMode;
    }
    if (panelViewMode === "wifi") {
      ethernetInfoExpanded = false;
      if (root.wifiEnabled && !root.scanning) {
        NosdCore.call("network.refresh_details", {
          kind: "wifi"
        });
      }
    } else {
      if (root.ethernetConnected) {
        NosdCore.call("network.refresh_details", {
          kind: "ethernet"
        });
      }
    }
  }

  // Effectively visible tracking
  readonly property bool effectivelyVisible: root.visible && Window.window && Window.window.visible

  onEffectivelyVisibleChanged: {
    if (effectivelyVisible) {
      if (root.wifiEnabled && !root.scanning) {
        NosdCore.call("network.refresh_details", {
          kind: "wifi"
        });
      }
      if (root.ethernetConnected) {
        NosdCore.call("network.refresh_details", {
          kind: "ethernet"
        });
      }
    }
  }

  onOpened: {
    // Restore last view if valid, otherwise choose what's available (prefer Wi‑Fi when both exist)
    if (Settings.data.network.networkPanelView) {
      const last = Settings.data.network.networkPanelView;
      if (last === "ethernet" && root.ethernetAvailable) {
        panelViewMode = "ethernet";
      } else {
        panelViewMode = "wifi";
      }
    } else {
      if (!root.wifiEnabled && root.ethernetAvailable) {
        panelViewMode = "ethernet";
      } else {
        panelViewMode = "wifi";
      }
    }
    panelViewPersistEnabled = true;
  }

  panelContent: Rectangle {
    color: "transparent"

    property real contentPreferredHeight: Math.min(mainColumn.implicitHeight + Style.margin2M, (root.screen?.height ?? 1080) * 0.7)

    ColumnLayout {
      id: mainColumn
      anchors.fill: parent
      anchors.topMargin: Style.marginS
      spacing: Style.marginS

      // Switch row: mode icon + label + settings gear + wifi toggle
      Item {
        Layout.fillWidth: true
        Layout.preferredHeight: Style.quickPanelRowHeight

        RowLayout {
          anchors.fill: parent
          anchors.leftMargin: Style.marginM
          anchors.rightMargin: Style.marginS
          spacing: Style.marginS

          NIcon {
            id: modeIcon
            icon: panelViewMode === "wifi" ? (root.wifiEnabled ? "wifi" : "wifi-off") : (root.ethernetAvailable ? (root.ethernetConnected ? "ethernet" : "ethernet") : "ethernet-off")
            pointSize: Style.fontSizeXL
            color: (panelViewMode === "wifi" ? root.wifiEnabled : root.ethernetConnected) ? Colors.accent : Colors.onShellSecondary
            MouseArea {
              anchors.fill: parent
              hoverEnabled: true
              onClicked: {
                if (panelViewMode === "wifi") {
                  if (root.ethernetAvailable) {
                    panelViewMode = "ethernet";
                  } else {
                    TooltipService.show(parent, I18n.tr("wifi.panel.no-ethernet-devices"));
                  }
                } else {
                  panelViewMode = "wifi";
                }
              }
              onEntered: TooltipService.show(parent, panelViewMode === "wifi" ? I18n.tr("common.wifi") : I18n.tr("common.ethernet"))
              onExited: TooltipService.hide()
            }
          }

          NText {
            Layout.fillWidth: true
            text: panelViewMode === "wifi" ? I18n.tr("common.wifi") : I18n.tr("common.ethernet")
            pointSize: Style.fontSizeM
            font.weight: Style.fontWeightMedium
            elide: Text.ElideRight
          }

          NIconButton {
            icon: "settings"
            colorFg: Colors.onShell
            tooltipText: I18n.tr("tooltips.open-settings")
            onClicked: SettingsPanelService.openToTab(SettingsPanel.Tab.Connections, 0, screen)
          }

          NToggle {
            id: wifiSwitch
            Layout.fillWidth: false
            visible: panelViewMode === "wifi"
            checked: root.wifiEnabled
            enabled: !root.airplaneModeEnabled && root.wifiAvailable
            onToggled: checked => NosdCore.call("network.set_wifi_enabled", {
                                                    enabled: checked
                                                  })
            baseSize: Style.baseWidgetSize * 0.7
          }
        }
      }

      // Mode switch (Wi‑Fi / Ethernet) — only when both are available
      NTabBar {
        id: modeTabBar
        visible: root.ethernetAvailable && root.wifiAvailable
        margins: Style.marginS
        Layout.fillWidth: true
        Layout.leftMargin: Style.marginS
        Layout.rightMargin: Style.marginS
        spacing: Style.marginM
        distributeEvenly: true
        currentIndex: root.panelViewMode === "wifi" ? 0 : 1
        onCurrentIndexChanged: {
          root.panelViewMode = (currentIndex === 0) ? "wifi" : "ethernet";
        }

        NTabButton {
          text: I18n.tr("common.wifi")
          tabIndex: 0
          checked: modeTabBar.currentIndex === 0
        }

        NTabButton {
          text: I18n.tr("common.ethernet")
          tabIndex: 1
          checked: modeTabBar.currentIndex === 1
        }
      }

      // Unified scrollable content (Wi‑Fi or Ethernet view)
      ColumnLayout {
        id: wifiSectionContainer
        visible: true
        Layout.fillWidth: true
        spacing: Style.marginM

        // Error message
        Rectangle {
          visible: panelViewMode === "wifi" && root.lastError.length > 0
          Layout.fillWidth: true
          Layout.preferredHeight: errorRow.implicitHeight + Style.margin2M
          color: Qt.alpha(Colors.mError, 0.1)
          radius: Style.radiusItem
          border.width: Style.borderS
          border.color: Colors.mError

          RowLayout {
            id: errorRow
            anchors.fill: parent
            anchors.margins: Style.marginM
            spacing: Style.marginS

            NIcon {
              icon: "warning"
              pointSize: Style.fontSizeL
              color: Colors.mError
            }

            NText {
              text: root.lastError
              color: Colors.mError
              pointSize: Style.fontSizeS
              wrapMode: Text.Wrap
              Layout.fillWidth: true
            }

            NIconButton {
              icon: "close"
              baseSize: Style.baseWidgetSize * 0.6
              onClicked: NosdCore.call("network.clear_error", {})
            }
          }
        }

        // Unified scrollable content
        NScrollView {
          id: contentScroll
          Layout.fillWidth: true
          Layout.fillHeight: true
          // Size the viewport from the content column's implicit height, not
          // the flickable's contentHeight: that property stays -1 (auto mode)
          // through the first layout pass, so reading it collapses the panel
          // on first open. Capped like the DDE applet — the list scrolls
          // inside instead of extending the popup.
          Layout.preferredHeight: Math.min(contentColumn.implicitHeight, Style.popupListMaxHeight)
          horizontalPolicy: ScrollBar.AlwaysOff
          verticalPolicy: ScrollBar.AsNeeded
          reserveScrollbarSpace: false

          ColumnLayout {
            id: contentColumn
            width: contentScroll.availableWidth
            spacing: Style.marginM

            // Wi‑Fi disabled state (flat, no card)
            Item {
              id: disabledBox
              visible: panelViewMode === "wifi" && !root.wifiEnabled
              Layout.fillWidth: true
              Layout.preferredHeight: disabledColumn.implicitHeight + Style.margin2M

              ColumnLayout {
                id: disabledColumn
                anchors.fill: parent
                anchors.margins: Style.marginM
                spacing: Style.marginL

                Item {
                  Layout.fillHeight: true
                }

                NIcon {
                  icon: "wifi-off"
                  pointSize: Style.emptyStateIconSize
                  color: Colors.onShellTertiary
                  Layout.alignment: Qt.AlignHCenter
                }

                NText {
                  text: I18n.tr("wifi.panel.disabled")
                  pointSize: Style.fontSizeL
                  color: Colors.onShellTertiary
                  Layout.alignment: Qt.AlignHCenter
                }

                NText {
                  text: I18n.tr("wifi.panel.enable-message")
                  pointSize: Style.fontSizeS
                  color: Colors.onShellTertiary
                  horizontalAlignment: Text.AlignHCenter
                  Layout.fillWidth: true
                  wrapMode: Text.WordWrap
                }

                Item {
                  Layout.fillHeight: true
                }
              }
            }

            // Scanning state (show when no networks and we haven't had any yet)
            Item {
              id: scanningBox
              visible: panelViewMode === "wifi" && root.wifiEnabled && root.wifiCount === 0 && root.scanning
              Layout.fillWidth: true
              Layout.preferredHeight: scanningColumn.implicitHeight + Style.margin2M

              ColumnLayout {
                id: scanningColumn
                anchors.fill: parent
                anchors.margins: Style.marginM
                spacing: Style.marginL

                Item {
                  Layout.fillHeight: true
                }

                NBusyIndicator {
                  running: visible && root.effectivelyVisible
                  color: Colors.accent
                  size: Style.baseWidgetSize
                  Layout.alignment: Qt.AlignHCenter
                }

                NText {
                  text: I18n.tr("wifi.panel.searching")
                  pointSize: Style.fontSizeM
                  color: Colors.onShellTertiary
                  Layout.alignment: Qt.AlignHCenter
                }

                Item {
                  Layout.fillHeight: true
                }
              }
            }

            // Empty state when no networks (only show after we've had networks before, meaning a real empty result)
            Item {
              id: emptyBox
              visible: panelViewMode === "wifi" && root.wifiEnabled && root.wifiCount === 0 && !root.scanning
              Layout.fillWidth: true
              Layout.preferredHeight: emptyColumn.implicitHeight + Style.margin2M

              ColumnLayout {
                id: emptyColumn
                anchors.fill: parent
                anchors.margins: Style.marginM
                spacing: Style.marginL

                Item {
                  Layout.fillHeight: true
                }

                NIcon {
                  icon: "wifi-question"
                  pointSize: Style.emptyStateIconSize
                  color: Colors.onShellTertiary
                  Layout.alignment: Qt.AlignHCenter
                }

                NText {
                  text: I18n.tr("wifi.panel.no-networks")
                  pointSize: Style.fontSizeL
                  color: Colors.onShellTertiary
                  Layout.alignment: Qt.AlignHCenter
                }

                Item {
                  Layout.fillHeight: true
                }
              }
            }

            // Networks list container (Wi‑Fi)
            ColumnLayout {
              id: networksList
              visible: panelViewMode === "wifi" && root.wifiEnabled && root.wifiCount > 0
              Layout.fillWidth: true
              spacing: Style.marginM

              WifiPrefs.WifiSubTab {
                showOnlyLists: true
                flat: true
              }
            }

            // Ethernet view
            Item {
              id: ethernetSection
              visible: panelViewMode === "ethernet"
              Layout.fillWidth: true
              Layout.preferredHeight: ethernetColumn.implicitHeight + Style.margin2M

              ColumnLayout {
                id: ethernetColumn
                anchors.fill: parent
                anchors.margins: Style.marginM
                spacing: Style.marginM

                // Section label
                NPanelSection {
                  text: I18n.tr("wifi.panel.available-interfaces")
                  Layout.fillWidth: true
                  visible: root.ethernetInterfaces.length > 0
                }

                // Empty state when no Ethernet devices
                ColumnLayout {
                  id: emptyEthColumn

                  Layout.fillWidth: true
                  Layout.alignment: Qt.AlignVCenter | Qt.AlignHCenter
                  Layout.preferredHeight: emptyEthColumn.implicitHeight + Style.margin2M
                  visible: root.ethernetInterfaces.length === 0
                  spacing: Style.marginL

                  Item {
                    Layout.fillHeight: true
                  }

                  NIcon {
                    icon: "ethernet-off"
                    pointSize: Style.emptyStateIconSize
                    color: Colors.onShellTertiary
                    Layout.alignment: Qt.AlignHCenter
                  }

                  NText {
                    text: I18n.tr("wifi.panel.no-ethernet-devices")
                    pointSize: Style.fontSizeL
                    color: Colors.onShellTertiary
                    Layout.alignment: Qt.AlignHCenter
                  }

                  Item {
                    Layout.fillHeight: true
                  }
                }

                // Interfaces list
                ColumnLayout {
                  id: ethIfacesList
                  visible: root.ethernetInterfaces.length > 0
                  width: parent.width
                  spacing: Style.marginXS

                  Repeater {
                    model: root.ethernetInterfaces
                    delegate: NBox {
                      id: ethItem

                      function getContentColors(defaultColors = ["transparent", Colors.onShell]) {
                        return defaultColors;
                      }

                      Layout.fillWidth: true
                      Layout.leftMargin: Style.marginXS
                      Layout.rightMargin: Style.marginXS
                      implicitHeight: ethItemColumn.implicitHeight + Style.margin2M
                      radius: Style.radiusRow
                      color: "transparent"

                      ColumnLayout {
                        id: ethItemColumn
                        width: parent.width - Style.margin2M
                        x: Style.marginM
                        y: Style.marginM
                        spacing: Style.marginS

                        // Main row matching Wi‑Fi card style
                        // Click handling for the whole header row is provided by a sibling MouseArea
                        // anchored to this row (defined right after this RowLayout).
                        RowLayout {
                          id: ethHeaderRow
                          Layout.fillWidth: true
                          spacing: Style.marginS

                          NIcon {
                            Layout.alignment: Qt.AlignLeft | Qt.AlignVCenter
                            horizontalAlignment: Text.AlignLeft
                            icon: root.currentIcon(true)
                            pointSize: Style.fontSizeXXL
                            color: ethItem.getContentColors()[1]
                          }

                          ColumnLayout {
                            Layout.fillWidth: true
                            spacing: Style.marginXXS

                            NText {
                              text: modelData.connectionName || modelData.ifname
                              pointSize: Style.fontSizeM
                              // Same weight as the Wi-Fi rows in this panel
                              // (WifiSubTab): connected is DemiBold, not Bold.
                              font.weight: modelData.connected ? Style.fontWeightSemiBold : Style.fontWeightMedium
                              color: ethItem.getContentColors()[1]
                              elide: Text.ElideRight
                              Layout.fillWidth: true
                            }

                            RowLayout {
                              spacing: Style.marginXS

                              NText {
                                text: {
                                  if (modelData.connected) {
                                    switch (root.connectivity) {
                                    case "full":
                                      return I18n.tr("common.connected");
                                    case "limited":
                                    case "unknown":
                                      return I18n.tr("wifi.panel.internet-limited");
                                    case "portal":
                                      return I18n.tr("wifi.panel.action-required");
                                    default:
                                      return root.connectivity;
                                    }
                                  }
                                  return I18n.tr("common.disconnected");
                                }
                                pointSize: Style.fontSizeXXS
                                color: Qt.alpha(ethItem.getContentColors()[1], Style.opacityHeavy)
                              }

                              // Network speed indicators (visible when connected and speed > 0)
                              RowLayout {
                                visible: (modelData.connected && root.connectivity === "full") && (root.rxSpeed > 0 || root.txSpeed > 0)
                                spacing: Style.marginXXS
                                Layout.leftMargin: Style.marginXS
                                Layout.fillWidth: false

                                NIcon {
                                  visible: root.rxSpeed > 0
                                  icon: "arrow-down"
                                  pointSize: Style.fontSizeXXS
                                  color: Qt.alpha(ethItem.getContentColors()[1], Style.opacityHeavy)
                                }

                                NText {
                                  visible: root.rxSpeed > 0
                                  text: SysStatUi.formatSpeed(root.rxSpeed)
                                  pointSize: Style.fontSizeXXS
                                  color: Qt.alpha(ethItem.getContentColors()[1], Style.opacityHeavy)
                                  elide: Text.ElideNone
                                }

                                Item {
                                  visible: root.rxSpeed > 0 && root.txSpeed > 0
                                  width: Style.marginXS
                                  height: 1
                                }

                                NIcon {
                                  visible: root.txSpeed > 0
                                  icon: "arrow-up"
                                  pointSize: Style.fontSizeXXS
                                  color: Qt.alpha(ethItem.getContentColors()[1], Style.opacityHeavy)
                                }

                                NText {
                                  visible: root.txSpeed > 0
                                  text: SysStatUi.formatSpeed(root.txSpeed)
                                  pointSize: Style.fontSizeXXS
                                  color: Qt.alpha(ethItem.getContentColors()[1], Style.opacityHeavy)
                                  elide: Text.ElideNone
                                }
                              }
                            }
                          }

                          // Info button on the right
                          NIconButton {
                            icon: "info"
                            tooltipText: I18n.tr("common.info")
                            baseSize: Style.baseWidgetSize * 0.75
                            colorBg: Colors.overlay("strong")
                            colorFg: Colors.onShell
                            colorBorder: "transparent"
                            colorBorderHover: "transparent"
                            enabled: true
                            visible: root.ethernetConnected
                            onClicked: root.toggleEthernetInfo(modelData.ifname)
                          }
                        }

                        // Click handling without anchors in a Layout-managed item
                        TapHandler {
                          target: ethHeaderRow
                          onTapped: root.toggleEthernetInfo(modelData.ifname)
                        }

                        // Inline Ethernet details
                        Rectangle {
                          id: ethInfoInline
                          visible: ethernetInfoExpanded && root.activeEthernetIf === modelData.ifname
                          Layout.fillWidth: true
                          color: Colors.overlay("field")
                          radius: Style.radiusItem
                          border.width: 0
                          implicitHeight: ethInfoGrid.implicitHeight + Style.margin2S
                          clip: true
                          Layout.topMargin: Style.marginXS

                          // Grid/List toggle
                          NIconButton {
                            anchors.top: parent.top
                            anchors.right: parent.right
                            anchors.margins: Style.marginS
                            icon: ethernetDetailsGrid ? "layout-list" : "layout-grid"
                            tooltipText: ethernetDetailsGrid ? I18n.tr("tooltips.list-view") : I18n.tr("tooltips.grid-view")
                            baseSize: Style.baseWidgetSize * 0.65
                            onClicked: {
                              ethernetDetailsGrid = !ethernetDetailsGrid;
                              Settings.data.network.ethernetDetailsViewMode = ethernetDetailsGrid ? "grid" : "list";
                            }
                            z: 1
                          }

                          GridLayout {
                            id: ethInfoGrid
                            anchors.fill: parent
                            anchors.margins: Style.marginS
                            anchors.rightMargin: Style.baseWidgetSize
                            flow: ethernetDetailsGrid ? GridLayout.TopToBottom : GridLayout.LeftToRight
                            rows: ethernetDetailsGrid ? 3 : 6
                            columns: ethernetDetailsGrid ? 2 : 1
                            columnSpacing: Style.marginM
                            rowSpacing: Style.marginXS
                            onColumnsChanged: {
                              if (ethInfoGrid.forceLayout) {
                                Qt.callLater(function () {
                                  ethInfoGrid.forceLayout();
                                });
                              }
                            }

                            // --- Item 1: Interface ---
                            RowLayout {
                              Layout.fillWidth: true
                              Layout.preferredWidth: 1
                              spacing: Style.marginXS
                              NIcon {
                                icon: "ethernet"
                                pointSize: Style.fontSizeXS
                                color: Colors.onShell
                                Layout.alignment: Qt.AlignVCenter
                                MouseArea {
                                  anchors.fill: parent
                                  hoverEnabled: true
                                  onEntered: TooltipService.show(parent, I18n.tr("wifi.panel.interface"))
                                  onExited: TooltipService.hide()
                                }
                              }
                              NText {
                                text: (root.activeEthernetDetails.ifname && root.activeEthernetDetails.ifname.length > 0) ? root.activeEthernetDetails.ifname : (root.activeEthernetIf || "-")
                                pointSize: Style.fontSizeXS
                                color: Colors.onShell
                                Layout.fillWidth: true
                                Layout.alignment: Qt.AlignVCenter
                                wrapMode: ethernetDetailsGrid ? Text.NoWrap : Text.WrapAtWordBoundaryOrAnywhere
                                elide: ethernetDetailsGrid ? Text.ElideRight : Text.ElideNone
                                maximumLineCount: ethernetDetailsGrid ? 1 : 6
                                clip: true

                                // Click-to-copy Ethernet interface name
                                MouseArea {
                                  anchors.fill: parent
                                  // Guard against undefined by normalizing to empty strings
                                  enabled: ((root.activeEthernetDetails.ifname || "").length > 0) || ((root.activeEthernetIf || "").length > 0)
                                  hoverEnabled: true
                                  cursorShape: Qt.PointingHandCursor
                                  onEntered: TooltipService.show(parent, I18n.tr("tooltips.copy-address"))
                                  onExited: TooltipService.hide()
                                  onClicked: {
                                    const value = (root.activeEthernetDetails.ifname && root.activeEthernetDetails.ifname.length > 0) ? root.activeEthernetDetails.ifname : (root.activeEthernetIf || "");
                                    if (value.length > 0) {
                                      NosdCore.call("clipboard.copy_text", {
                                        "text": value
                                      });
                                      ToastService.showNotice(I18n.tr("common.ethernet"), I18n.tr("common.copied-to-clipboard"), "ethernet");
                                    }
                                  }
                                }
                              }
                            }

                            // --- Item 2: Hardware Address ---
                            RowLayout {
                              Layout.fillWidth: true
                              Layout.preferredWidth: 1
                              spacing: Style.marginXS
                              NIcon {
                                icon: "hash"
                                pointSize: Style.fontSizeXS
                                color: Colors.onShell
                                Layout.alignment: Qt.AlignVCenter
                                MouseArea {
                                  anchors.fill: parent
                                  hoverEnabled: true
                                  onEntered: TooltipService.show(parent, I18n.tr("bluetooth.panel.device-address"))
                                  onExited: TooltipService.hide()
                                }
                              }
                              NText {
                                text: root.activeEthernetDetails.hwAddr || "-"
                                pointSize: Style.fontSizeXS
                                color: Colors.onShell
                                Layout.fillWidth: true
                                Layout.alignment: Qt.AlignVCenter
                                wrapMode: ethernetDetailsGrid ? Text.NoWrap : Text.WrapAtWordBoundaryOrAnywhere
                                elide: ethernetDetailsGrid ? Text.ElideRight : Text.ElideNone
                                maximumLineCount: ethernetDetailsGrid ? 1 : 6
                                clip: true

                                MouseArea {
                                  anchors.fill: parent
                                  enabled: (root.activeEthernetDetails.hwAddr || "").length > 0
                                  hoverEnabled: true
                                  cursorShape: Qt.PointingHandCursor
                                  onEntered: TooltipService.show(parent, I18n.tr("tooltips.copy-address"))
                                  onExited: TooltipService.hide()
                                  onClicked: {
                                    const value = root.activeEthernetDetails.hwAddr || "";
                                    if (value.length > 0) {
                                      NosdCore.call("clipboard.copy_text", {
                                        "text": value
                                      });
                                      ToastService.showNotice(I18n.tr("common.ethernet"), I18n.tr("common.copied-to-clipboard"), "ethernet");
                                    }
                                  }
                                }
                              }
                            }

                            // --- Item 3: Link speed ---
                            RowLayout {
                              Layout.fillWidth: true
                              Layout.preferredWidth: 1
                              spacing: Style.marginXS
                              NIcon {
                                icon: "gauge"
                                pointSize: Style.fontSizeXS
                                color: Colors.onShell
                                Layout.alignment: Qt.AlignVCenter
                                MouseArea {
                                  anchors.fill: parent
                                  hoverEnabled: true
                                  onEntered: TooltipService.show(parent, I18n.tr("wifi.panel.link-speed"))
                                  onExited: TooltipService.hide()
                                }
                              }
                              NText {
                                text: (root.activeEthernetDetails.speed && root.activeEthernetDetails.speed.length > 0) ? root.activeEthernetDetails.speed : "-"
                                pointSize: Style.fontSizeXS
                                color: Colors.onShell
                                Layout.fillWidth: true
                                Layout.alignment: Qt.AlignVCenter
                                wrapMode: ethernetDetailsGrid ? Text.NoWrap : Text.WrapAtWordBoundaryOrAnywhere
                                elide: ethernetDetailsGrid ? Text.ElideRight : Text.ElideNone
                                maximumLineCount: ethernetDetailsGrid ? 1 : 6
                                clip: true
                              }
                            }

                            // --- Item 4: IPv4 || IPv6 ---
                            RowLayout {
                              Layout.fillWidth: true
                              Layout.preferredWidth: 1
                              spacing: Style.marginXS
                              NIcon {
                                icon: "network"
                                pointSize: Style.fontSizeXS
                                color: Colors.onShell
                                Layout.alignment: Qt.AlignVCenter
                                MouseArea {
                                  anchors.fill: parent
                                  hoverEnabled: true
                                  onEntered: TooltipService.show(parent, root.ipVersion === 4 ? I18n.tr("wifi.panel.ipv4") : I18n.tr("wifi.panel.ipv6"))
                                  onExited: TooltipService.hide()
                                  onClicked: {
                                    root.ipVersion = root.ipVersion === 4 ? 6 : 4;
                                    TooltipService.show(parent, root.ipVersion === 4 ? I18n.tr("wifi.panel.ipv4") : I18n.tr("wifi.panel.ipv6"));
                                  }
                                }
                              }
                              NText {
                                text: root.ipVersion === 4 ? (root.activeEthernetDetails.ipv4 || "-") : ((root.activeEthernetDetails.ipv6 || []).join(", ") || "-")
                                pointSize: Style.fontSizeXS
                                color: Colors.onShell
                                Layout.fillWidth: true
                                Layout.alignment: Qt.AlignVCenter
                                wrapMode: ethernetDetailsGrid ? Text.NoWrap : Text.WrapAtWordBoundaryOrAnywhere
                                elide: ethernetDetailsGrid ? Text.ElideRight : Text.ElideNone
                                maximumLineCount: ethernetDetailsGrid ? 1 : 6
                                clip: true

                                // Click-to-copy Ethernet IP address
                                MouseArea {
                                  anchors.fill: parent
                                  enabled: root.ipVersion === 4 ? (root.activeEthernetDetails.ipv4 || "").length > 0 : (root.activeEthernetDetails.ipv6 || []).length > 0
                                  hoverEnabled: true
                                  cursorShape: Qt.PointingHandCursor
                                  onEntered: TooltipService.show(parent, I18n.tr("tooltips.copy-address"))
                                  onExited: TooltipService.hide()
                                  onClicked: {
                                    const value = root.ipVersion === 4 ? (root.activeEthernetDetails.ipv4 || "") : ((root.activeEthernetDetails.ipv6 || []).join(", ") || "");
                                    if (value.length > 0) {
                                      NosdCore.call("clipboard.copy_text", {
                                        "text": value
                                      });
                                      ToastService.showNotice(I18n.tr("common.ethernet"), I18n.tr("common.copied-to-clipboard"), "ethernet");
                                    }
                                  }
                                }
                              }
                            }

                            // --- Item 5: DNS ---
                            RowLayout {
                              Layout.fillWidth: true
                              Layout.preferredWidth: 1
                              spacing: Style.marginXS
                              NIcon {
                                icon: "world"
                                pointSize: Style.fontSizeXS
                                color: Colors.onShell
                                Layout.alignment: Qt.AlignVCenter
                                MouseArea {
                                  anchors.fill: parent
                                  hoverEnabled: true
                                  onEntered: TooltipService.show(parent, root.ipVersion === 4 ? I18n.tr("wifi.panel.dns") + " (" + I18n.tr("wifi.panel.ipv4") + ")" : I18n.tr("wifi.panel.dns") + " (" + I18n.tr("wifi.panel.ipv6") + ")")
                                  onExited: TooltipService.hide()
                                  onClicked: {
                                    root.ipVersion = root.ipVersion === 4 ? 6 : 4;
                                    TooltipService.show(parent, root.ipVersion === 4 ? I18n.tr("wifi.panel.dns") + " (" + I18n.tr("wifi.panel.ipv4") + ")" : I18n.tr("wifi.panel.dns") + " (" + I18n.tr("wifi.panel.ipv6") + ")");
                                  }
                                }
                              }
                              NText {
                                text: root.ipVersion === 4 ? ((root.activeEthernetDetails.dns4 || []).join(", ") || "-") : ((root.activeEthernetDetails.dns6 || []).join(", ") || "-")
                                pointSize: Style.fontSizeXS
                                color: Colors.onShell
                                Layout.fillWidth: true
                                Layout.alignment: Qt.AlignVCenter
                                wrapMode: ethernetDetailsGrid ? Text.NoWrap : Text.WrapAtWordBoundaryOrAnywhere
                                elide: ethernetDetailsGrid ? Text.ElideRight : Text.ElideNone
                                maximumLineCount: ethernetDetailsGrid ? 1 : 6
                                clip: true

                                // Click-to-copy Ethernet DNS
                                MouseArea {
                                  anchors.fill: parent
                                  enabled: root.ipVersion === 4 ? (root.activeEthernetDetails.dns4 || []).length > 0 : (root.activeEthernetDetails.dns6 || []).length > 0
                                  hoverEnabled: true
                                  cursorShape: Qt.PointingHandCursor
                                  onEntered: TooltipService.show(parent, I18n.tr("tooltips.copy-address"))
                                  onExited: TooltipService.hide()
                                  onClicked: {
                                    const value = root.ipVersion === 4 ? ((root.activeEthernetDetails.dns4 || []).join(", ") || "") : ((root.activeEthernetDetails.dns6 || []).join(", ") || "");
                                    if (value.length > 0) {
                                      NosdCore.call("clipboard.copy_text", {
                                        "text": value
                                      });
                                      ToastService.showNotice(I18n.tr("common.ethernet"), I18n.tr("common.copied-to-clipboard"), "ethernet");
                                    }
                                  }
                                }
                              }
                            }

                            // --- Item 6: Gateway ---
                            RowLayout {
                              Layout.fillWidth: true
                              Layout.preferredWidth: 1
                              spacing: Style.marginXS
                              NIcon {
                                icon: "router"
                                pointSize: Style.fontSizeXS
                                color: Colors.onShell
                                Layout.alignment: Qt.AlignVCenter
                                MouseArea {
                                  anchors.fill: parent
                                  hoverEnabled: true
                                  onEntered: TooltipService.show(parent, root.ipVersion === 4 ? I18n.tr("common.gateway") + " (" + I18n.tr("wifi.panel.ipv4") + ")" : I18n.tr("common.gateway") + " (" + I18n.tr("wifi.panel.ipv6") + ")")
                                  onExited: TooltipService.hide()
                                  onClicked: {
                                    root.ipVersion = root.ipVersion === 4 ? 6 : 4;
                                    TooltipService.show(parent, root.ipVersion === 4 ? I18n.tr("common.gateway") + " (" + I18n.tr("wifi.panel.ipv4") + ")" : I18n.tr("common.gateway") + " (" + I18n.tr("wifi.panel.ipv6") + ")");
                                  }
                                }
                              }
                              NText {
                                text: root.ipVersion === 4 ? (root.activeEthernetDetails.gateway4 || "-") : ((root.activeEthernetDetails.gateway6 || []).join(", ") || "-")
                                pointSize: Style.fontSizeXS
                                color: Colors.onShell
                                Layout.fillWidth: true
                                Layout.alignment: Qt.AlignVCenter
                                wrapMode: ethernetDetailsGrid ? Text.NoWrap : Text.WrapAtWordBoundaryOrAnywhere
                                elide: ethernetDetailsGrid ? Text.ElideRight : Text.ElideNone
                                maximumLineCount: ethernetDetailsGrid ? 1 : 6
                                clip: true

                                // Click-to-copy Ethernet Gateway
                                MouseArea {
                                  anchors.fill: parent
                                  enabled: root.ipVersion === 4 ? (root.activeEthernetDetails.gateway4 || "").length > 0 : (root.activeEthernetDetails.gateway6 || []).length > 0
                                  hoverEnabled: true
                                  cursorShape: Qt.PointingHandCursor
                                  onEntered: TooltipService.show(parent, I18n.tr("tooltips.copy-address"))
                                  onExited: TooltipService.hide()
                                  onClicked: {
                                    const value = root.ipVersion === 4 ? (root.activeEthernetDetails.gateway4 || "") : ((root.activeEthernetDetails.gateway6 || []).join(", ") || "");
                                    if (value.length > 0) {
                                      NosdCore.call("clipboard.copy_text", {
                                        "text": value
                                      });
                                      ToastService.showNotice(I18n.tr("common.ethernet"), I18n.tr("common.copied-to-clipboard"), "ethernet");
                                    }
                                  }
                                }
                              }
                            }
                          }
                        }
                      }
                    }
                  }
                }
              }
            }
          }
        }
      }
    }
  }
}

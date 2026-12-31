import Nosd.Core 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Window
import Quickshell

import qs.Commons
import qs.Modules.Panels.Bluetooth
import qs.Services.Hardware
import qs.Services.Networking
import qs.Services.System
import qs.Services.UI
import qs.Widgets

Item {
  id: root
  Layout.fillWidth: true
  implicitHeight: mainLayout.implicitHeight

  readonly property var networkState: NosdCore.topic("network.state").data
  readonly property bool airplaneModeEnabled: root.networkState.airplaneModeEnabled === true
  readonly property var bluetoothState: NosdCore.topic("bluetooth.state").data
  readonly property bool bluetoothAvailable: root.bluetoothState.available === true
  readonly property bool bluetoothEnabled: root.bluetoothState.enabled === true
  readonly property bool bluetoothBlocked: root.bluetoothState.blocked === true
  readonly property bool isDiscoverable: root.bluetoothState.discoverable === true
  readonly property bool scanningActive: root.bluetoothState.scanningActive === true
  readonly property bool pinRequired: root.bluetoothState.pinRequired === true
  readonly property string pinDeviceAddress: root.bluetoothState.pinDeviceAddress || ""
  // Combined visibility check: tab must be visible AND the window must be visible
  readonly property bool effectivelyVisible: root.visible && Window.window && Window.window.visible
  readonly property string discoveryOwner: BluetoothUi.newOwner("settings-bluetooth")
  readonly property bool scanWanted: root.effectivelyVisible && !root.showOnlyLists && root.bluetoothAvailable && root.bluetoothEnabled

  property bool _ownsDiscoverable: false
  property bool _discoveryHeld: false

  NosdSubscription {
    topics: ["network.state", "bluetooth.state", "bluetooth.devices"]
    active: root.effectivelyVisible
  }

  // Configuration for shared use (e.g. by BluetoothPanel)
  property bool showOnlyLists: false

  BluetoothDeviceListModel {
    id: connectedModel
    group: "connected"
  }
  BluetoothDeviceListModel {
    id: pairedModel
    group: "paired"
  }
  BluetoothDeviceListModel {
    id: availableModel
    group: "available"
    hideUnnamed: Settings.data.network.bluetoothHideUnnamedDevices === true
  }

  // For managing expanded device details
  property string expandedDeviceKey: ""

  // Scanning ownership lives in the daemon's bluetooth.start_discovery /
  // stop_discovery reference counter (keyed by a stable owner string).
  // Several BluetoothSubTab instances stay alive at once (keep-alive panels
  // preload the settings view while hidden); each acquires while visible and
  // releases when hidden or destroyed. Discoverable keeps its per-instance
  // ownership here — no second surface toggles it.
  function _syncScanningState() {
    if (!root.bluetoothAvailable)
      return;
    if (root.scanWanted) {
      Logger.d("BluetoothPrefs", "Panel/tab active");
      NosdCore.call("bluetooth.start_discovery", {
        owner: root.discoveryOwner
      });
      root._discoveryHeld = true;
      if (!root.isDiscoverable && !root._ownsDiscoverable) {
        NosdCore.call("bluetooth.set_discoverable", {
          enabled: true
        });
        root._ownsDiscoverable = true;
      }
    } else {
      Logger.d("BluetoothPrefs", "Panel/tab inactive");
      if (root._discoveryHeld) {
        root._discoveryHeld = false;
        NosdCore.call("bluetooth.stop_discovery", {
          owner: root.discoveryOwner
        });
      }
      if (root._ownsDiscoverable) {
        root._ownsDiscoverable = false;
        if (root.isDiscoverable) {
          NosdCore.call("bluetooth.set_discoverable", {
            enabled: false
          });
        }
      }
    }
  }

  onScanWantedChanged: root._syncScanningState()
  onIsDiscoverableChanged: {
    if (root.scanWanted && !root.isDiscoverable && root.bluetoothAvailable) {
      NosdCore.call("bluetooth.set_discoverable", {
        enabled: true
      });
      root._ownsDiscoverable = true;
    }
  }
  Component.onCompleted: {
    if (root.scanWanted)
      root._syncScanningState();
  }

  Component.onDestruction: {
    // Release only what this instance owns; the daemon keeps scanning
    // alive while any other owner (sibling sub-tab, CC detail page) holds
    // its own reference.
    if (root.bluetoothAvailable) {
      if (root._discoveryHeld) {
        root._discoveryHeld = false;
        NosdCore.call("bluetooth.stop_discovery", {
          owner: root.discoveryOwner
        });
      }
      if (root._ownsDiscoverable) {
        root._ownsDiscoverable = false;
        if (root.isDiscoverable) {
          NosdCore.call("bluetooth.set_discoverable", {
            enabled: false
          });
        }
      }
    }
    Logger.d("BluetoothPrefs", "Panel closed");
  }

  ColumnLayout {
    id: mainLayout
    anchors.left: parent.left
    anchors.right: parent.right
    spacing: root.showOnlyLists ? Style.marginM : Style.settingsGroupSpacing

    // Master toggle — a DDE SettingsGroup of one row (§3.5.4); the
    // discoverable caption is the row's own description.
    NToggle {
      visible: !root.showOnlyLists
      Layout.fillWidth: true
      label: I18n.tr("common.bluetooth")
      description: (root.bluetoothEnabled && root.isDiscoverable) ? I18n.tr("panels.connections.bluetooth-discoverable", {
                                                                               hostName: (NosdCore.topic("hardware.host").data.hostName || "")
                                                                             }) : ""
      icon: root.bluetoothEnabled ? "bluetooth" : "bluetooth-off"
      checked: root.bluetoothEnabled
      enabled: !root.airplaneModeEnabled && root.bluetoothAvailable && !root.bluetoothBlocked
      onToggled: checked => NosdCore.call("bluetooth.set_enabled", {
                                             enabled: checked
                                           })
    }

    // Device List [1] (Connected)
    ListView {
      id: connectedList
      visible: connectedModel.count > 0 && root.bluetoothEnabled
      Layout.fillWidth: true
      Layout.preferredHeight: contentHeight
      clip: true
      interactive: false
      boundsBehavior: Flickable.StopAtBounds
      spacing: Style.settingsGroupGap
      model: connectedModel
      header: NDccHead {
        label: I18n.tr("bluetooth.panel.connected-devices")
        width: connectedList.width
      }
      delegate: nboxDelegate
    }

    // Devices List [2] (Paired)
    ListView {
      id: pairedList
      visible: pairedModel.count > 0 && root.bluetoothEnabled
      Layout.fillWidth: true
      Layout.preferredHeight: contentHeight
      clip: true
      interactive: false
      boundsBehavior: Flickable.StopAtBounds
      spacing: Style.settingsGroupGap
      model: pairedModel
      header: NDccHead {
        label: I18n.tr("bluetooth.panel.paired-devices")
        width: pairedList.width
      }
      delegate: nboxDelegate
    }

    // Device List [3] (Available)
    ColumnLayout {
      visible: !root.showOnlyLists && availableModel.groupCount > 0 && root.bluetoothEnabled
      Layout.fillWidth: true
      spacing: Style.marginS

      ListView {
        id: availableList
        Layout.fillWidth: true
        Layout.preferredHeight: contentHeight
        clip: true
        interactive: false
        boundsBehavior: Flickable.StopAtBounds
        spacing: Style.settingsGroupGap
        model: availableModel
        header: NDccHead {
          label: I18n.tr("bluetooth.panel.available-devices")
          // The head's right-edge note is the scanning indicator — the dcc
          // header puts a widget there (settingsheaderitem.cpp:52).
          note: root.scanningActive ? I18n.tr("bluetooth.panel.scanning") : ""
          width: availableList.width
        }
        delegate: nboxDelegate
      }

      NText {
        visible: availableModel.count === 0 && availableModel.groupCount > 0
        text: I18n.tr("panels.connections.bluetooth-devices-unnamed")
        pointSize: Style.fontSizeS
        color: Colors.onShellTertiary
        horizontalAlignment: Text.AlignHCenter
        Layout.fillWidth: true
      }
    }

    ColumnLayout {
      spacing: Style.settingsGroupGap
      visible: !root.showOnlyLists && root.bluetoothEnabled
      Layout.fillWidth: true

      NToggle {
        label: I18n.tr("panels.connections.bluetooth-auto-connect-label")
        checked: Settings.data.network.bluetoothAutoConnect
        onToggled: checked => Settings.data.network.bluetoothAutoConnect = checked
      }

      NToggle {
        label: I18n.tr("panels.connections.hide-unnamed-devices-label")
        checked: Settings.data.network.bluetoothHideUnnamedDevices
        onToggled: checked => Settings.data.network.bluetoothHideUnnamedDevices = checked
      }
    }
  }

  // Shared Delegate — a DDE row; pairing/connected state reads through the
  // spinner, the accent check and the status text instead of filled colors.
  Component {
    id: nboxDelegate
    NDccRow {
      id: device

      required property string key
      required property string address
      required property string name
      required property string alias
      required property string displayName
      required property string deviceIcon
      required property string signalIcon
      required property int signalPercent
      required property bool hasRssi
      required property int rssi
      required property int battery
      required property bool paired
      required property bool trusted
      required property bool connected
      required property bool blocked
      required property bool connecting
      required property bool disconnecting
      required property bool pairing
      required property bool busy
      required property bool autoConnect
      required property bool canConnect
      required property bool canDisconnect
      required property bool canPair
      required property string group

      readonly property var entry: ({
                                      "key": key,
                                      "address": address,
                                      "name": name,
                                      "alias": alias,
                                      "displayName": displayName,
                                      "deviceIcon": deviceIcon,
                                      "signalIcon": signalIcon,
                                      "signalPercent": signalPercent,
                                      "rssi": hasRssi ? rssi : null,
                                      "battery": battery,
                                      "paired": paired,
                                      "trusted": trusted,
                                      "connected": connected,
                                      "blocked": blocked,
                                      "connecting": connecting,
                                      "disconnecting": disconnecting,
                                      "pairing": pairing,
                                      "busy": busy,
                                      "autoConnect": autoConnect,
                                      "canConnect": canConnect,
                                      "canDisconnect": canDisconnect,
                                      "canPair": canPair,
                                      "group": group
                                    })

      readonly property bool isBusy: busy
      readonly property bool isExpanded: root.expandedDeviceKey === (entry?.key || entry?.address || "")
      readonly property var batteryPercent: BluetoothUi.batteryPercent(entry)

      clip: true
      width: ListView.view.width
      height: implicitHeight

      ColumnLayout {
        id: deviceColumn
        Layout.fillWidth: true
        spacing: Style.marginS

        RowLayout {
          id: deviceLayout
          Layout.fillWidth: true
          spacing: Style.marginM
          Layout.alignment: Qt.AlignVCenter

          NIcon {
            Layout.alignment: Qt.AlignLeft | Qt.AlignVCenter
            horizontalAlignment: Text.AlignLeft
            icon: entry?.deviceIcon || "bt-device-generic"
            pointSize: Style.fontSizeXXL
            color: Colors.onShell
          }

          ColumnLayout {
            Layout.fillWidth: true
            Layout.minimumWidth: 0
            spacing: Style.marginXXS

            NText {
              text: BluetoothUi.displayName(entry)
              pointSize: Style.fontSizeM
              font.weight: entry?.connected ? Style.fontWeightSemiBold : Style.fontWeightMedium
              elide: Text.ElideRight
              color: Colors.onShell
              Layout.fillWidth: true
              Layout.minimumWidth: 0
            }

            NText {
              text: {
                const k = BluetoothUi.statusKey(entry);
                if (k === "pairing")
                  return I18n.tr("common.pairing");
                if (k === "blocked")
                  return I18n.tr("bluetooth.panel.blocked");
                if (k === "connecting")
                  return I18n.tr("common.connecting");
                if (k === "disconnecting")
                  return I18n.tr("common.disconnecting");
                if (k === "connected")
                  return I18n.tr("common.connected");
                return "";
              }
              visible: text !== ""
              pointSize: Style.fontSizeXS
              color: Colors.onShellTertiary
            }

            RowLayout {
              visible: device.batteryPercent !== null
              spacing: Style.marginS
              NIcon {
                icon: HardwareUi.batteryIcon(device.batteryPercent !== null ? device.batteryPercent : 0, false, false, device.batteryPercent !== null)
                pointSize: Style.fontSizeXS
                color: Colors.onShellTertiary
              }
              NText {
                numeric: true
                text: device.batteryPercent === null ? "-" : (device.batteryPercent + "%")
                pointSize: Style.fontSizeXS
                color: Colors.onShellTertiary
              }
            }
          }

          NIcon {
            visible: (entry?.connected ?? false) && !(entry?.disconnecting ?? false)
            icon: "check"
            pointSize: Style.fontSizeXL
            color: Colors.accent
            Layout.alignment: Qt.AlignVCenter
          }

          RowLayout {
            spacing: Style.marginS

            NBusyIndicator {
              visible: device.isBusy
              running: visible && root.effectivelyVisible
              color: Colors.onShell
              size: Style.baseWidgetSize * 0.5
            }

            // Secondary actions on the hovered row only, same rule as the
            // Wi-Fi list (DESIGN §3.2 / §3.5.4).
            NIconButton {
              visible: device.hovered && (entry?.connected ?? false) && !(entry?.disconnecting ?? false)
              icon: "info"
              tooltipText: I18n.tr("common.info")
              baseSize: Style.baseWidgetSize * 0.75
              colorBg: Colors.overlay("field")
              colorFg: Colors.onShell
              colorBorder: "transparent"
              colorBorderHover: "transparent"
              onClicked: {
                const key = entry?.key || entry?.address || "";
                root.expandedDeviceKey = (root.expandedDeviceKey === key) ? "" : key;
              }
            }

            NIconButton {
              visible: device.hovered && !root.showOnlyLists && ((entry?.paired ?? false) || (entry?.trusted ?? false)) && !(entry?.connected ?? false) && !device.isBusy && !(entry?.blocked ?? false)
              icon: "trash"
              tooltipText: I18n.tr("common.unpair")
              baseSize: Style.baseWidgetSize * 0.75
              colorBg: Colors.overlay("field")
              colorFg: Colors.alert
              colorBorder: "transparent"
              colorBorderHover: "transparent"
              onClicked: {
                if (entry?.address) {
                  NosdCore.call("bluetooth.forget", {
                    address: entry.address
                  });
                }
              }
            }

            NIconButton {
              visible: device.hovered && (entry?.connected ?? false) && !(entry?.disconnecting ?? false)
              icon: "bluetooth-off"
              tooltipText: I18n.tr("common.disconnect")
              baseSize: Style.baseWidgetSize * 0.75
              colorBg: Colors.overlay("field")
              colorFg: Colors.onShell
              colorBorder: "transparent"
              colorBorderHover: "transparent"
              onClicked: {
                if (entry?.address) {
                  NosdCore.call("bluetooth.disconnect", {
                    address: entry.address
                  });
                }
              }
            }
          }
        }

        // The row is the connect/pair action. TapHandler leaves the row-end
        // buttons their own clicks (same shape as WifiSubTab).
        TapHandler {
          enabled: !(entry?.connected ?? false) && !device.isBusy && !(entry?.blocked ?? false) && (device.canConnect || (!root.showOnlyLists && device.canPair))
          acceptedButtons: Qt.LeftButton
          cursorShape: Qt.PointingHandCursor
          onTapped: {
            if (!entry?.address)
              return;
            if (!root.showOnlyLists && device.canPair) {
              NosdCore.call("bluetooth.pair", {
                address: entry.address
              });
            } else {
              NosdCore.call("bluetooth.connect", {
                address: entry.address
              });
            }
          }
        }

        // Expanded info section
        Rectangle {
          visible: device.isExpanded
          Layout.fillWidth: true
          implicitHeight: infoColumn.implicitHeight + Style.margin2S
          radius: Style.radiusItem
          color: Colors.overlay("field")
          border.width: Style.borderS
          border.color: Colors.borderShell
          clip: true

          GridLayout {
            id: infoColumn
            anchors.fill: parent
            anchors.margins: Style.marginS
            flow: GridLayout.TopToBottom
            rows: 3
            columns: 2
            columnSpacing: Style.marginM
            rowSpacing: Style.marginXS

            // --- Item 1: Signal Strength ---
            RowLayout {
              Layout.fillWidth: true
              Layout.preferredWidth: 1
              spacing: Style.marginXS
              NIcon {
                icon: entry?.signalIcon || "antenna-bars-off"
                pointSize: Style.fontSizeXS
                color: Colors.onShell
              }
              NText {
                text: BluetoothUi.signalStrengthText(entry)
                pointSize: Style.fontSizeXS
                color: Colors.onShell
                Layout.fillWidth: true
              }
            }

            // --- Item 2: Battery ---
            RowLayout {
              Layout.fillWidth: true
              Layout.preferredWidth: 1
              spacing: Style.marginXS
              NIcon {
                icon: HardwareUi.batteryIcon(device.batteryPercent !== null ? device.batteryPercent : 0, false, false, device.batteryPercent !== null)
                pointSize: Style.fontSizeXS
                color: Colors.onShell
              }
              NText {
                numeric: true
                text: device.batteryPercent === null ? "-" : (device.batteryPercent + "%")
                pointSize: Style.fontSizeXS
                color: Colors.onShell
                Layout.fillWidth: true
              }
            }
            // --- Item 3: Pair state ---
            RowLayout {
              Layout.fillWidth: true
              Layout.preferredWidth: 1
              spacing: Style.marginXS
              NIcon {
                icon: "link"
                pointSize: Style.fontSizeXS
                color: Colors.onShell
              }
              NText {
                text: entry?.paired ? I18n.tr("common.yes") : I18n.tr("common.no")
                pointSize: Style.fontSizeXS
                color: Colors.onShell
                Layout.fillWidth: true
              }
            }
            // --- Item 4: Trust state ---
            RowLayout {
              Layout.fillWidth: true
              Layout.preferredWidth: 1
              spacing: Style.marginXS
              NIcon {
                icon: "shield-check"
                pointSize: Style.fontSizeXS
                color: Colors.onShell
              }
              NText {
                text: entry?.trusted ? I18n.tr("common.yes") : I18n.tr("common.no")
                pointSize: Style.fontSizeXS
                color: Colors.onShell
                Layout.fillWidth: true
              }
            }
            // --- Item 5: Address ---
            RowLayout {
              Layout.fillWidth: true
              Layout.preferredWidth: 1
              spacing: Style.marginXS
              NIcon {
                icon: "hash"
                pointSize: Style.fontSizeXS
                color: Colors.onShell
              }
              NText {
                text: entry?.address || "-"
                pointSize: Style.fontSizeXS
                color: Colors.onShell
                Layout.fillWidth: true
              }
            }
            // --- Item 6: Auto-connect ---
            RowLayout {
              Layout.fillWidth: true
              Layout.preferredWidth: 1
              Layout.topMargin: -Style.marginXXS
              spacing: Style.marginXS
              visible: Settings.data.network.bluetoothAutoConnect
              NIcon {
                icon: entry?.autoConnect ? "repeat" : "repeat-off"
                pointSize: Style.fontSizeXS
              }
              NCheckbox {
                label: I18n.tr("common.auto-connect")
                labelSize: Style.fontSizeXS
                baseSize: Style.baseWidgetSize * 0.5
                checked: entry?.autoConnect === true
                onToggled: checked => {
                  if (entry?.address) {
                    NosdCore.call("bluetooth.set_auto_connect", {
                      address: entry.address,
                      enabled: checked
                    });
                  }
                }
              }
            }
          }
        }
      }
    }
  }

  // PIN Authentication Overlay (This part needs some love :P)
  Rectangle {
    id: pinOverlay
    visible: !root.showOnlyLists && root.pinRequired
    anchors.centerIn: parent
    width: Math.min(parent.width * 0.9, 400)
    height: pinCol.implicitHeight + Style.margin2L
    color: Colors.maskShell
    radius: Style.radiusWindow
    border.color: Colors.borderShell
    border.width: Style.borderS
    z: 1000

    MouseArea {
      anchors.fill: parent
      acceptedButtons: Qt.AllButtons
      onClicked: mouse => mouse.accepted = true
      onWheel: wheel => wheel.accepted = true
    }

    ColumnLayout {
      id: pinCol
      anchors.fill: parent
      anchors.margins: Style.marginL
      spacing: Style.marginL

      NIcon {
        icon: "lock"
        pointSize: Style.emptyStateIconSize
        color: Colors.accent
        Layout.alignment: Qt.AlignHCenter
      }
      NText {
        text: I18n.tr("panels.connections.authentication-required")
        pointSize: Style.fontSizeXL
        font.weight: Style.fontWeightSemiBold
        color: Colors.onShell
        horizontalAlignment: Text.AlignHCenter
        Layout.fillWidth: true
      }
      NText {
        text: I18n.tr("panels.connections.pin-instructions")
        pointSize: Style.fontSizeM
        color: Colors.onShellTertiary
        wrapMode: Text.WordWrap
        horizontalAlignment: Text.AlignHCenter
        Layout.fillWidth: true
      }
      NTextInput {
        id: pinInput
        Layout.fillWidth: true
        placeholderText: "123456"
        inputIconName: "key"
        onVisibleChanged: {
          if (visible) {
            text = "";
            inputItem.forceActiveFocus();
          }
        }
        inputItem.onEditingFinished: {
          if (text.length > 0) {
            if (root.pinDeviceAddress) {
              NosdCore.call("bluetooth.submit_pin", {
                address: root.pinDeviceAddress,
                pin: text
              });
            }
            text = "";
          }
        }
      }
      RowLayout {
        Layout.alignment: Qt.AlignHCenter
        spacing: Style.marginM
        NButton {
          text: I18n.tr("common.cancel")
          icon: "x"
          onClicked: {
            if (root.pinDeviceAddress) {
              NosdCore.call("bluetooth.cancel_pair", {
                address: root.pinDeviceAddress
              });
            }
          }
        }
        NButton {
          text: I18n.tr("common.confirm")
          icon: "check"
          backgroundColor: Colors.accent
          textColor: Colors.onPrimary
          enabled: pinInput.text.length > 0
          onClicked: {
            if (root.pinDeviceAddress) {
              NosdCore.call("bluetooth.submit_pin", {
                address: root.pinDeviceAddress,
                pin: pinInput.text
              });
            }
            pinInput.text = "";
          }
        }
      }
    }
  }
}

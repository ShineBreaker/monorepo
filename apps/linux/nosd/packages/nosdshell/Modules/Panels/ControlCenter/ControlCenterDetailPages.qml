import Nosd.Core 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Window
import qs.Commons
import qs.Modules.Panels.Bluetooth
import qs.Services.Hardware
import qs.Services.Networking
import qs.Services.UI
import qs.Widgets

/**
* ControlCenterDetailPages - quick-control detail pages (DESIGN §3.5.2/§3.5.4).
*
* Wi-Fi / Bluetooth / VPN lists: 36 px rows, 1 px overlay("hover")
* separators, connected row shows an accent ✓ and a signal glyph. Logic comes
* from the same services as the standalone panels, so the list and the panel
* can never disagree about state.
*/
Item {
  id: root

  property var screen: null
  property string page: "wifi"

  readonly property var networkState: NosdCore.topic("network.state").data
  readonly property bool wifiEnabled: root.networkState.wifiEnabled === true
  readonly property bool airplaneModeEnabled: root.networkState.airplaneModeEnabled === true
  readonly property string connectivity: root.networkState.connectivity || "unknown"
  readonly property var wifiModel: NosdCore.listModel("network.wifi")
  readonly property var vpnModel: NosdCore.listModel("network.vpn")
  readonly property var bluetoothState: NosdCore.topic("bluetooth.state").data
  readonly property bool bluetoothAvailable: root.bluetoothState.available === true
  readonly property bool bluetoothEnabled: root.bluetoothState.enabled === true
  readonly property bool bluetoothBlocked: root.bluetoothState.blocked === true

  BluetoothDeviceListModel {
    id: bluetoothListModel
  }

  implicitHeight: body.implicitHeight

  // Bluetooth discovery follows the page through the daemon's owner
  // accounting (bluetooth.start_discovery/stop_discovery): acquire while the
  // bluetooth list is showing AND the panel is actually open, release
  // otherwise. The detail page is keep-alive inside the control center, so
  // leaving the page, closing the panel and destroying the component all must
  // drop ownership.
  readonly property bool effectivelyVisible: root.visible && Window.window && Window.window.visible
  readonly property bool btScanWanted: page === "bluetooth" && effectivelyVisible && bluetoothAvailable && bluetoothEnabled
  readonly property string bluetoothDiscoveryOwner: BluetoothUi.newOwner("cc-bluetooth")
  property bool _btDiscoveryHeld: false

  function _syncBtScan() {
    if (!root.bluetoothAvailable)
      return;
    if (root.btScanWanted) {
      NosdCore.call("bluetooth.start_discovery", {
        owner: root.bluetoothDiscoveryOwner
      });
      root._btDiscoveryHeld = true;
    } else if (root._btDiscoveryHeld) {
      root._btDiscoveryHeld = false;
      NosdCore.call("bluetooth.stop_discovery", {
        owner: root.bluetoothDiscoveryOwner
      });
    }
  }

  onBtScanWantedChanged: _syncBtScan()

  Component.onCompleted: {
    if (page === "wifi" && root.wifiEnabled) {
      NosdCore.call("network.refresh_details", {
        kind: "wifi"
      });
    } else if (page === "vpn") {
      NosdCore.call("vpn.refresh", {});
    }
    _syncBtScan();
  }

  Component.onDestruction: {
    if (root._btDiscoveryHeld && root.bluetoothAvailable) {
      root._btDiscoveryHeld = false;
      NosdCore.call("bluetooth.stop_discovery", {
        owner: root.bluetoothDiscoveryOwner
      });
    }
  }

  Connections {
    target: root
    function onPageChanged() {
      if (page === "wifi" && root.wifiEnabled) {
        NosdCore.call("network.refresh_details", {
          kind: "wifi"
        });
      } else if (page === "vpn") {
        NosdCore.call("vpn.refresh", {});
      }
      // Bluetooth is driven solely by btScanWanted (page is one of its
      // inputs), so page switches go through onBtScanWantedChanged.
    }
  }

  ColumnLayout {
    id: body
    anchors.left: parent.left
    anchors.right: parent.right
    anchors.top: parent.top
    spacing: 0

    // ---- Wi-Fi: power switch row + network rows ----
    ColumnLayout {
      Layout.fillWidth: true
      visible: root.page === "wifi"
      spacing: Style.settingsGroupGap

      NToggle {
        label: I18n.tr("common.wifi")
        icon: root.wifiEnabled ? "wifi" : "wifi-off"
        checked: root.wifiEnabled
        enabled: !root.airplaneModeEnabled
        onToggled: checked => NosdCore.call("network.set_wifi_enabled", {
                                                        enabled: checked
                                                      })
      }

      NHeader {
        label: I18n.tr("common.available")
      }

      ListView {
        id: wifiList
        visible: root.wifiEnabled && root.wifiModel.count > 0
        Layout.fillWidth: true
        Layout.preferredHeight: Math.min(contentHeight, Style.quickControlPanelHeight)
        clip: true
        interactive: contentHeight > height
        boundsBehavior: Flickable.StopAtBounds
        model: root.wifiModel

        delegate: DetailRow {
          required property string ssid
          required property int signal
          required property bool connected
          required property string security
          width: wifiList.width
          height: implicitHeight
          glyph: NetworkUi.getSignalInfo(signal, connected, root.connectivity).icon
          glyphColor: connected ? Colors.accent : Colors.onShellSecondary
          rowText: ssid
          secondary: connected ? I18n.tr("common.connected") : (NetworkUi.isSecured(security) ? security : I18n.tr("wifi.panel.security-open"))
          secondaryColor: Colors.onShellTertiary
          check: connected
          onClicked: {
            if (connected) {
              NosdCore.call("network.disconnect", {
                ssid: ssid
              });
            } else {
              NosdCore.call("network.scan", {});
              NosdCore.call("network.connect", {
                ssid: ssid,
                password: "",
                security: security
              });
            }
          }
        }
      }

      NText {
        Layout.fillWidth: true
        Layout.leftMargin: Style.marginS
        Layout.rightMargin: Style.marginS
        Layout.topMargin: Style.marginS
        visible: root.wifiEnabled && root.wifiModel.count === 0
        text: I18n.tr("wifi.panel.no-networks")
        pointSize: Style.fontSizeS
        color: Colors.onShellTertiary
      }
    }

    // ---- Bluetooth: adapter switch row + device rows ----
    ColumnLayout {
      Layout.fillWidth: true
      visible: root.page === "bluetooth"
      spacing: Style.settingsGroupGap

      NToggle {
        label: I18n.tr("common.bluetooth")
        icon: root.bluetoothEnabled ? "bluetooth" : "bluetooth-off"
        checked: root.bluetoothEnabled
        enabled: !root.airplaneModeEnabled && root.bluetoothAvailable && !root.bluetoothBlocked
        onToggled: checked => NosdCore.call("bluetooth.set_enabled", {
                                               enabled: checked
                                             })
      }

      ListView {
        id: bluetoothList
        visible: root.bluetoothEnabled && bluetoothListModel.count > 0
        Layout.fillWidth: true
        Layout.preferredHeight: contentHeight
        interactive: false
        clip: false
        model: bluetoothListModel

        delegate: DetailRow {
          required property string address
          required property string deviceIcon
          required property string displayName
          required property bool connected
          required property bool busy
          width: bluetoothList.width
          height: implicitHeight
          glyph: deviceIcon || "bt-device-generic"
          glyphColor: connected ? Colors.accent : Colors.onShellSecondary
          rowText: displayName
          secondary: connected ? I18n.tr("common.connected") : (busy ? I18n.tr("common.connecting") : "")
          secondaryColor: Colors.onShellTertiary
          check: connected
          onClicked: {
            if (!address)
              return;
            if (connected) {
              NosdCore.call("bluetooth.disconnect", {
                              address: address
                            });
            } else {
              NosdCore.call("bluetooth.connect", {
                              address: address
                            });
            }
          }
        }
      }

      NText {
        Layout.fillWidth: true
        Layout.leftMargin: Style.marginS
        Layout.rightMargin: Style.marginS
        Layout.topMargin: Style.marginS
        visible: root.bluetoothEnabled && bluetoothListModel.count === 0
        text: I18n.tr("bluetooth.panel.no-devices")
        pointSize: Style.fontSizeS
        color: Colors.onShellTertiary
      }
    }

    // ---- VPN ----
    ColumnLayout {
      Layout.fillWidth: true
      visible: root.page === "vpn"
      spacing: Style.settingsGroupGap

      ListView {
        id: vpnList
        visible: root.vpnModel.count > 0
        Layout.fillWidth: true
        Layout.preferredHeight: Math.min(contentHeight, Style.quickControlPanelHeight)
        clip: true
        interactive: contentHeight > height
        boundsBehavior: Flickable.StopAtBounds
        model: root.vpnModel

        delegate: DetailRow {
          required property string uuid
          required property string name
          required property bool active
          width: vpnList.width
          height: implicitHeight
          glyph: active ? "shield-lock" : "shield-off"
          glyphColor: active ? Colors.accent : Colors.onShellSecondary
          rowText: name
          secondary: active ? I18n.tr("common.connected") : ""
          secondaryColor: Colors.onShellTertiary
          check: active
          onClicked: NosdCore.call("vpn.toggle", {
                                     uuid: uuid
                                   })
        }
      }
    }
  }

  // A 36 px list row (DESIGN §3.5.4) reusing the settings-row chrome: glyph,
  // name, secondary text, accent check when active. An NDccRow, so these lists
  // share the row fill, hover, auto head/tail corners and (20, 10) padding.
  // The row's label is `rowText` rather than `text` so the NText inside the
  // row isn't shadowed by an Item-level `text` property.
  component DetailRow: NDccRow {
    property string glyph: ""
    property color glyphColor: Colors.onShellSecondary
    property string rowText: ""
    property string secondary: ""
    property color secondaryColor: Colors.onShellTertiary
    property bool check: false

    clickable: true

    NIcon {
      Layout.preferredWidth: Style.fontSizeXL
      Layout.preferredHeight: Style.fontSizeXL
      Layout.alignment: Qt.AlignVCenter
      icon: glyph
      color: glyphColor
    }

    NText {
      Layout.fillWidth: true
      Layout.minimumWidth: 0
      Layout.alignment: Qt.AlignVCenter
      verticalAlignment: Text.AlignVCenter
      text: rowText
      pointSize: Style.fontSizeM
      color: Colors.onShell
      elide: Text.ElideRight
    }

    NText {
      visible: secondary !== ""
      Layout.alignment: Qt.AlignVCenter
      verticalAlignment: Text.AlignVCenter
      text: secondary
      pointSize: Style.fontSizeS
      color: secondaryColor
      elide: Text.ElideRight
    }

    NIcon {
      visible: check
      Layout.alignment: Qt.AlignVCenter
      icon: "check"
      pointSize: Style.fontSizeL
      color: Colors.accent
    }
  }
}

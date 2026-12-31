import Nosd.Core 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import qs.Commons
import qs.Modules.MainScreen
import qs.Modules.Panels.Settings
import qs.Services.Networking
import qs.Services.UI
import qs.Widgets

SmartPanel {
  id: root

  readonly property var networkState: NosdCore.topic("network.state").data
  readonly property bool airplaneModeEnabled: root.networkState.airplaneModeEnabled === true
  readonly property var bluetoothState: NosdCore.topic("bluetooth.state").data
  readonly property bool bluetoothAvailable: root.bluetoothState.available === true
  readonly property bool bluetoothEnabled: root.bluetoothState.enabled === true
  readonly property bool bluetoothBlocked: root.bluetoothState.blocked === true
  readonly property bool scanningActive: root.bluetoothState.scanningActive === true
  readonly property bool effectivelyVisible: root.visible && Window.window && Window.window.visible
  readonly property string discoveryOwner: BluetoothUi.newOwner("bluetooth-panel")
  readonly property bool scanWanted: root.effectivelyVisible && root.bluetoothAvailable && root.bluetoothEnabled
  property bool _discoveryHeld: false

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

  NosdSubscription {
    topics: ["network.state", "bluetooth.state", "bluetooth.devices"]
    active: root.effectivelyVisible
  }

  function _syncDiscovery() {
    if (!root.bluetoothAvailable)
      return;
    if (root.scanWanted) {
      NosdCore.call("bluetooth.start_discovery", {
        owner: root.discoveryOwner
      });
      root._discoveryHeld = true;
    } else if (root._discoveryHeld) {
      root._discoveryHeld = false;
      NosdCore.call("bluetooth.stop_discovery", {
        owner: root.discoveryOwner
      });
    }
  }

  onScanWantedChanged: root._syncDiscovery()
  Component.onCompleted: root._syncDiscovery()
  Component.onDestruction: {
    if (root._discoveryHeld && root.bluetoothAvailable) {
      root._discoveryHeld = false;
      NosdCore.call("bluetooth.stop_discovery", {
        owner: root.discoveryOwner
      });
    }
  }

  dimsBackground: false

  preferredWidth: Math.round(300 * Style.uiScaleRatio)

  panelContent: Item {
    id: panelContent

    property real contentPreferredHeight: Math.min(Math.min(mainLayout.implicitHeight, Style.popupListMaxHeight) + Style.margin2M, (root.screen?.height ?? 1080) * 0.7)

    function disconnectDevice(device) {
      if (device?.address) {
        NosdCore.call("bluetooth.disconnect", {
          address: device.address
        });
      }
    }

    NScrollView {
      id: scrollView
      anchors.fill: parent
      horizontalPolicy: ScrollBar.AlwaysOff
      verticalPolicy: ScrollBar.AsNeeded
      reserveScrollbarSpace: false

      ColumnLayout {
        id: mainLayout
        width: scrollView.availableWidth
        spacing: Style.marginS

        // Toggle switch row + auto-connect + settings gear
        Item {
          Layout.fillWidth: true
          Layout.preferredHeight: Style.quickPanelRowHeight
          Layout.topMargin: Style.marginS
          visible: root.bluetoothAvailable

          RowLayout {
            anchors.fill: parent
            anchors.leftMargin: Style.marginM
            anchors.rightMargin: Style.marginS
            spacing: Style.marginXS

            NIcon {
              icon: "bluetooth"
              pointSize: Style.fontSizeXL
              color: root.bluetoothEnabled ? Colors.accent : Colors.onShellSecondary
            }

            NText {
              Layout.fillWidth: true
              text: I18n.tr("common.bluetooth")
              pointSize: Style.fontSizeM
              elide: Text.ElideRight
            }

            NIconButton {
              icon: Settings.data.network.bluetoothAutoConnect ? "bluetooth-connected" : "bluetooth"
              colorFg: Settings.data.network.bluetoothAutoConnect ? Colors.accent : Colors.onShellTertiary
              tooltipText: Settings.data.network.bluetoothAutoConnect ? I18n.tr("tooltips.bluetooth-auto-connect-on") : I18n.tr("tooltips.bluetooth-auto-connect-off")
              onClicked: Settings.data.network.bluetoothAutoConnect = !Settings.data.network.bluetoothAutoConnect
            }

            NIconButton {
              icon: "settings"
              colorFg: Colors.onShell
              tooltipText: I18n.tr("tooltips.open-settings")
              onClicked: SettingsPanelService.openToTab(SettingsPanel.Tab.Connections, 1, screen)
            }

            // DSwitchButton at the end of the switch row
            NToggle {
              Layout.fillWidth: false
              label: ""
              checked: root.bluetoothEnabled
              enabled: !root.airplaneModeEnabled && root.bluetoothAvailable && !root.bluetoothBlocked
              onToggled: checked => NosdCore.call("bluetooth.set_enabled", {
                                                     enabled: checked
                                                   })
            }
          }
        }

        NText {
          Layout.fillWidth: true
          Layout.leftMargin: Style.marginM
          Layout.rightMargin: Style.marginM
          visible: !root.bluetoothAvailable
          text: I18n.tr("bluetooth.panel.unavailable")
          pointSize: Style.fontSizeS
          color: Colors.onShellTertiary
        }

        // ---- Connected devices ----
        NPanelSection {
          text: I18n.tr("bluetooth.panel.connected-devices")
          Layout.fillWidth: true
          visible: connectedModel.count > 0
        }

        ListView {
          id: connectedList
          visible: connectedModel.count > 0
          Layout.fillWidth: true
          Layout.preferredHeight: contentHeight
          clip: true
          interactive: false
          boundsBehavior: Flickable.StopAtBounds
          spacing: Style.marginS
          model: connectedModel
          delegate: BtDeviceRow {
            width: connectedList.width
            height: Style.quickPanelRowHeight
            onDisconnectRequested: device => panelContent.disconnectDevice(device)
            onDetailsRequested: device => SettingsPanelService.openToTab(SettingsPanel.Tab.Connections, 1, screen)
          }
        }

        // ---- Paired devices ----
        NPanelSection {
          text: I18n.tr("bluetooth.panel.paired-devices")
          Layout.fillWidth: true
          visible: pairedModel.count > 0
        }

        ListView {
          id: pairedList
          visible: pairedModel.count > 0
          Layout.fillWidth: true
          Layout.preferredHeight: contentHeight
          clip: true
          interactive: false
          boundsBehavior: Flickable.StopAtBounds
          spacing: Style.marginS
          model: pairedModel
          delegate: BtDeviceRow {
            width: pairedList.width
            height: Style.quickPanelRowHeight
            onDisconnectRequested: device => panelContent.disconnectDevice(device)
            onDetailsRequested: device => SettingsPanelService.openToTab(SettingsPanel.Tab.Connections, 1, screen)
          }
        }

        // ---- Available devices ----
        NPanelSection {
          text: I18n.tr("bluetooth.panel.available-devices")
          Layout.fillWidth: true
          visible: root.bluetoothEnabled
        }

        NText {
          Layout.fillWidth: true
          Layout.leftMargin: Style.marginM
          Layout.rightMargin: Style.marginM
          visible: root.bluetoothEnabled && availableModel.count === 0 && !root.scanningActive
          text: I18n.tr("bluetooth.panel.no-devices")
          pointSize: Style.fontSizeS
          color: Colors.onShellTertiary
        }

        ListView {
          id: availableList
          visible: availableModel.count > 0
          Layout.fillWidth: true
          Layout.preferredHeight: contentHeight
          clip: true
          interactive: false
          boundsBehavior: Flickable.StopAtBounds
          spacing: Style.marginS
          model: availableModel
          delegate: BtDeviceRow {
            width: availableList.width
            height: Style.quickPanelRowHeight
            onDisconnectRequested: device => panelContent.disconnectDevice(device)
          }
        }

        Item {
          Layout.preferredHeight: Style.marginS
        }
      }
    }
  }
}

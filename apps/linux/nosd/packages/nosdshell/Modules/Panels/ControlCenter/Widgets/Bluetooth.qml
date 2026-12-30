import Nosd.Core 1.0
import QtQuick.Layouts
import Quickshell
import qs.Commons
import qs.Services.Networking
import qs.Services.UI
import qs.Widgets

NIconButtonHot {
  id: root
  property ShellScreen screen
  readonly property var networkState: NosdCore.topic("network.state").data
  readonly property bool airplaneModeEnabled: root.networkState.airplaneModeEnabled === true

  NosdSubscription {
    topics: ["network.state"]
    active: true
  }

  icon: !BluetoothService.enabled ? "bluetooth-off" : ((BluetoothService.connectedDevices && BluetoothService.connectedDevices.length > 0) ? "bluetooth-connected" : "bluetooth")
  tooltipText: I18n.tr("common.bluetooth")
  onClicked: {
    var p = PanelService.getPanel("bluetoothPanel", screen);
    if (p)
      p.toggle(this);
  }
  onRightClicked: {
    if (!root.airplaneModeEnabled) {
      BluetoothService.setBluetoothEnabled(!BluetoothService.enabled);
    }
  }
}

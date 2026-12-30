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
  readonly property var bluetoothState: NosdCore.topic("bluetooth.state").data
  readonly property bool bluetoothAvailable: root.bluetoothState.available === true
  readonly property bool bluetoothEnabled: root.bluetoothState.enabled === true
  readonly property bool bluetoothConnected: (Number(root.bluetoothState.connectedCount) || 0) > 0

  NosdSubscription {
    topics: ["network.state", "bluetooth.state"]
    active: true
  }

  icon: !root.bluetoothEnabled ? "bluetooth-off" : (root.bluetoothConnected ? "bluetooth-connected" : "bluetooth")
  tooltipText: I18n.tr("common.bluetooth")
  onClicked: {
    var p = PanelService.getPanel("bluetoothPanel", screen);
    if (p)
      p.toggle(this);
  }
  onRightClicked: {
    if (!root.airplaneModeEnabled && root.bluetoothAvailable) {
      NosdCore.call("bluetooth.set_enabled", {
        enabled: !root.bluetoothEnabled
      });
    }
  }
}

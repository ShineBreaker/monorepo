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
  readonly property bool wifiAvailable: root.networkState.wifiAvailable === true
  readonly property var bluetoothState: NosdCore.topic("bluetooth.state").data
  readonly property bool bluetoothAvailable: root.bluetoothState.available === true

  NosdSubscription {
    topics: ["network.state", "bluetooth.state"]
    active: true
  }

  icon: !root.airplaneModeEnabled ? "plane-off" : "plane"
  hot: root.airplaneModeEnabled
  tooltipText: I18n.tr("toast.airplane-mode.title")
  onClicked: {
    NosdCore.call("network.set_airplane_mode", {
      enabled: !root.airplaneModeEnabled
    });
  }
  enabled: root.wifiAvailable && root.bluetoothAvailable
}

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
  readonly property bool wifiEnabled: root.networkState.wifiEnabled === true
  readonly property bool airplaneModeEnabled: root.networkState.airplaneModeEnabled === true
  readonly property int wifiCount: root.networkState.wifiCount || 0

  NosdSubscription {
    topics: ["network.state"]
    active: true
  }

  icon: NetworkUi.getIcon(root.networkState, root.wifiCount, false)
  tooltipText: NetworkUi.getStatusText(root.networkState, true)
  onClicked: {
    var panel = PanelService.getPanel("networkPanel", screen);
    panel?.toggle(this);
  }
  onRightClicked: {
    if (!root.airplaneModeEnabled) {
      NosdCore.call("network.set_wifi_enabled", {
        enabled: !root.wifiEnabled
      });
    }
  }
}

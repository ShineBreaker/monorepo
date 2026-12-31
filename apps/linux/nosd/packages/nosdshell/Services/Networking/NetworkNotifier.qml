pragma Singleton

import Nosd.Core 1.0
import QtQuick
import Quickshell
import qs.Commons
import qs.Services.UI

/**
 * 网络 / VPN 操作结果的 toast 展示。
 * 状态与数据来自 Nosd.Core topic；这里只监听 daemon 发布的一次性结果事件。
 */
Singleton {
  id: root

  readonly property var networkState: NosdCore.topic("network.state").data
  readonly property var vpnData: NosdCore.topic("network.vpn").data

  NosdSubscription {
    topics: ["network.state", "network.vpn"]
    active: true
  }

  Connections {
    target: NosdCore
    function onEventReceived(topic, name, payload) {
      if (name !== "toast" || !payload) {
        return;
      }
      const kind = payload.kind || "";
      const targetName = payload.name || "";
      switch (kind) {
      case "wifiConnected":
        ToastService.showNotice(I18n.tr("common.wifi"), I18n.tr("toast.wifi.connected", {
                                                               "ssid": targetName
                                                             }), "wifi");
        break;
      case "wifiDisconnected":
        ToastService.showNotice(I18n.tr("common.wifi"), I18n.tr("toast.wifi.disconnected", {
                                                               "ssid": targetName
                                                             }), "wifi-off");
        break;
      case "wifiIncorrectPassword":
        ToastService.showWarning(I18n.tr("common.wifi"), I18n.tr("toast.wifi.incorrect-password"), "wifi-exclamation");
        break;
      case "wifiNetworkNotFound":
        ToastService.showWarning(I18n.tr("common.wifi"), I18n.tr("toast.wifi.network-not-found"), "wifi-exclamation");
        break;
      case "wifiConnectionTimeout":
        ToastService.showWarning(I18n.tr("common.wifi"), I18n.tr("toast.wifi.connection-timeout"), "wifi-exclamation");
        break;
      case "wifiConnectionFailed":
        ToastService.showWarning(I18n.tr("common.wifi"), I18n.tr("toast.wifi.connection-failed"), "wifi-exclamation");
        break;
      case "vpnConnected":
        ToastService.showNotice(targetName, I18n.tr("toast.vpn.connected", {
                                                    "name": targetName
                                                  }), "shield-lock");
        break;
      case "vpnDisconnected":
        ToastService.showNotice(targetName, I18n.tr("toast.vpn.disconnected", {
                                                    "name": targetName
                                                  }), "shield-off");
        break;
      }
    }
  }
}

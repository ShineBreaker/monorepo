pragma Singleton

import QtQuick
import Quickshell
import qs.Commons

/**
 * 网络与 VPN 的纯显示派生：不持有状态、不轮询、不发命令。
 * 状态由 Nosd.Core 的 network.state / network.wifi / network.vpn topic 直接绑定。
 */
Singleton {
  id: root

  readonly property var supportedSecurityTypes: [
    {
      key: "open",
      name: I18n.tr("wifi.panel.security-open")
    },
    {
      key: "wep",
      name: I18n.tr("wifi.panel.security-wep")
    },
    {
      key: "wpa-psk",
      name: I18n.tr("wifi.panel.security-wpa")
    },
    {
      key: "wpa2-psk",
      name: I18n.tr("wifi.panel.security-wpa23")
    },
    {
      key: "sae",
      name: I18n.tr("wifi.panel.security-wpa3")
    },
    {
      key: "wpa-eap",
      name: I18n.tr("wifi.panel.security-wpa-ent")
    },
    {
      key: "wpa2-eap",
      name: I18n.tr("wifi.panel.security-wpa2-ent")
    },
    {
      key: "wpa3-eap",
      name: I18n.tr("wifi.panel.security-wpa3-ent")
    }
  ]

  function getSignalInfo(signal, isConnected, connectivity) {
    const strength = Number(signal) || 0;
    let icon = "";
    if (isConnected) {
      if (connectivity === "limited") {
        icon = "wifi-exclamation";
      } else if (connectivity === "portal" || connectivity === "unknown") {
        icon = "wifi-question";
      }
    }
    const label = strength >= 80 ? I18n.tr("wifi.signal.excellent") : strength >= 60 ? I18n.tr("wifi.signal.good") : strength >= 35 ? I18n.tr("wifi.signal.fair") : strength >= 15 ? I18n.tr("wifi.signal.poor") : I18n.tr("wifi.signal.weak");
    if (!icon) {
      icon = strength >= 80 ? "wifi" : strength >= 60 ? "wifi-3" : strength >= 35 ? "wifi-2" : strength >= 15 ? "wifi-1" : "wifi-0";
    }
    return {
      icon,
      label
    };
  }

  function isSecured(security) {
    return !!security && security !== "--" && String(security).trim() !== "";
  }

  function isEnterprise(security) {
    if (!security) {
      return false;
    }
    const s = String(security).toUpperCase();
    return s.indexOf("802.1X") !== -1 || s.indexOf("EAP") !== -1 || s.indexOf("ENTERPRISE") !== -1;
  }

  function getIcon(state, wifiCount, forceEthernet) {
    const airplane = !!state && state.airplaneModeEnabled === true;
    const ethernetConnected = !!state && state.ethernetConnected === true;
    const ethernetAvailable = !!state && state.ethernetAvailable === true;
    const wifiAvailable = !!state && state.wifiAvailable === true;
    const wifiEnabled = !!state && state.wifiEnabled === true;
    const wifiConnected = !!state && state.wifiConnected === true;
    const connecting = !!state && state.connecting === true;
    const connectivity = (state && state.connectivity) || "unknown";

    if (airplane && !forceEthernet) {
      return "plane";
    }
    if (ethernetConnected || forceEthernet) {
      switch (connectivity) {
      case "limited":
        return "ethernet-exclamation";
      case "portal":
      case "unknown":
        return "ethernet-question";
      case "full":
        return "ethernet";
      default:
        return "ethernet-off";
      }
    }
    if (wifiAvailable || !forceEthernet) {
      if (!wifiEnabled) {
        return "wifi-off";
      }
      if (wifiConnected) {
        const details = (state && state.activeWifiDetails) || ({});
        const signal = details.signal !== undefined && details.signal !== "" ? details.signal : 0;
        return getSignalInfo(signal, true, connectivity).icon;
      }
      if (connecting || wifiCount > 0) {
        return "wifi-question";
      }
    }
    return (ethernetAvailable || ethernetConnected) ? "ethernet-off" : wifiAvailable ? "wifi-0" : "wifi-off";
  }

  function getStatusText(state, showSpeed) {
    if (!state) {
      return "";
    }
    const connecting = state.connecting === true;
    const connectingTo = state.connectingTo || "";
    if (connecting) {
      return connectingTo ? I18n.tr("common.connecting") + " " + connectingTo : I18n.tr("common.connecting");
    }
    if (state.airplaneModeEnabled === true) {
      return I18n.tr("toast.airplane-mode.title");
    }
    if (state.wifiEnabled !== true) {
      return "";
    }
    if (state.ethernetConnected === true) {
      const eth = state.activeEthernetDetails || ({});
      const interfaces = state.ethernetInterfaces || [];
      const name = eth.connectionName || (interfaces.length > 0 ? interfaces[0].connectionName : "") || "";
      const speed = eth.speed || "";
      return (name + (showSpeed && speed ? " - " + speed : ""));
    }
    if (state.wifiConnected === true) {
      const wl = state.activeWifiDetails || ({});
      const speed = wl.rateShort || wl.rate || "";
      const name = state.activeWifiSsid || wl.connectionName || "";
      return (name + (showSpeed && speed ? " - " + speed : ""));
    }
    return "";
  }
}

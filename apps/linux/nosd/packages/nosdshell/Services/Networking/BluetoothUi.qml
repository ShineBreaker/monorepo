pragma Singleton

import QtQuick
import Quickshell
import qs.Commons

/**
 * 蓝牙纯显示派生：不持有状态、不轮询、不发命令。
 * 状态与设备列表由 Nosd.Core 的 bluetooth.state / bluetooth.devices topic 直接绑定。
 */
Singleton {
  id: root

  function displayName(row) {
    if (!row)
      return "";
    return row.displayName || row.name || row.alias || row.address || "";
  }

  function statusKey(row) {
    if (!row)
      return "";
    if (row.pairing)
      return "pairing";
    if (row.blocked)
      return "blocked";
    if (row.connecting)
      return "connecting";
    if (row.disconnecting)
      return "disconnecting";
    if (row.connected)
      return "connected";
    return "";
  }

  function signalStrengthText(row) {
    if (!row || row.rssi === null || row.rssi === undefined)
      return I18n.tr("bluetooth.panel.signal-text-unknown");
    const p = Number(row.signalPercent) || 0;
    if (p >= 80)
      return I18n.tr("bluetooth.panel.signal-text-excellent");
    if (p >= 60)
      return I18n.tr("bluetooth.panel.signal-text-good");
    if (p >= 40)
      return I18n.tr("bluetooth.panel.signal-text-fair");
    if (p >= 20)
      return I18n.tr("bluetooth.panel.signal-text-poor");
    return I18n.tr("bluetooth.panel.signal-text-very-poor");
  }

  // Rust 行对象的 battery 是 0..100 百分比，-1 表示无电量数据。
  function batteryPercent(row) {
    if (!row)
      return null;
    const value = Number(row.battery);
    if (!Number.isFinite(value) || value < 0)
      return null;
    return Math.max(0, Math.min(100, Math.round(value)));
  }

  // 过滤未命名/纯地址设备（对齐原 BluetoothSubTab 的隐藏未命名设备逻辑）。
  function isNamedDevice(row) {
    if (!row)
      return false;
    const name = String(row.name || row.alias || "").trim();
    if (name.length === 0)
      return false;
    const lower = name.toLowerCase();
    if (lower === "unknown" || lower === "unnamed" || lower === "n/a" || lower === "na")
      return false;
    const addr = String(row.address || "");
    const normName = lower.replace(/[^0-9a-z]/g, "");
    const normAddr = addr.toLowerCase().replace(/[^0-9a-z]/g, "");
    if (normName.length > 0 && normName === normAddr)
      return false;
    const macRegexComb = /^(([0-9A-Fa-f]{2}[:\-]){5}[0-9A-Fa-f]{2}|([0-9A-Fa-f]{4}\.){2}[0-9A-Fa-f]{4}|[0-9A-Fa-f]{12})$/;
    if (macRegexComb.test(name))
      return false;
    return true;
  }

  function newOwner(prefix) {
    const base = String(prefix || "bt");
    return base + "-" + Date.now().toString(36) + "-" + Math.random().toString(36).slice(2, 8);
  }
}

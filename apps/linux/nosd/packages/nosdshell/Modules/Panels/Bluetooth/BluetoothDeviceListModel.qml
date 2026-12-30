import Nosd.Core 1.0
import QtQuick
import qs.Services.Networking

// bluetooth.devices 的增量镜像模型：按设备地址做 diff，仅对变化字段
// setProperty，避免 RSSI 刷新时整表清空重建 delegate。
ListModel {
  id: root

  // "" 表示除 blocked 外的全部设备（控制中心详情页）；否则按 daemon
  // 的 group 字段取 "connected" / "paired" / "available"。
  property string group: ""
  property bool hideUnnamed: false
  // 过滤 hideUnnamed 之前的同组设备数量，供空态与分组标题判定。
  property int groupCount: 0

  readonly property int sourceRevision: NosdCore.topic("bluetooth.devices").rev
  property bool _syncQueued: false
  property bool _destroyed: false

  onSourceRevisionChanged: root._scheduleSync()
  onGroupChanged: root._scheduleSync()
  onHideUnnamedChanged: root._scheduleSync()
  Component.onCompleted: root._scheduleSync()
  Component.onDestruction: root._destroyed = true

  function _scheduleSync() {
    if (root._syncQueued || root._destroyed)
      return;
    root._syncQueued = true;
    Qt.callLater(function () {
      if (!root._destroyed)
        root._syncNow();
    });
  }

  function _normalizeRow(row) {
    const address = String(row.address || row.key || "");
    const name = String(row.name || "");
    const alias = String(row.alias || "");
    const rawRssi = row.rssi !== null && row.rssi !== undefined ? Number(row.rssi) : NaN;
    const hasRssi = Number.isFinite(rawRssi);
    const rawBattery = Number(row.battery);
    return {
      "key": String(row.key || address),
      "address": address,
      "name": name,
      "alias": alias,
      "displayName": String(row.displayName || name || alias || address),
      "deviceIcon": String(row.deviceIcon || "bt-device-generic"),
      "signalIcon": String(row.signalIcon || "antenna-bars-off"),
      "signalPercent": Math.round(Number(row.signalPercent) || 0),
      "hasRssi": hasRssi,
      "rssi": hasRssi ? Math.round(rawRssi) : 0,
      "battery": Number.isFinite(rawBattery) ? Math.round(rawBattery) : -1,
      "paired": row.paired === true,
      "trusted": row.trusted === true,
      "connected": row.connected === true,
      "blocked": row.blocked === true,
      "connecting": row.connecting === true,
      "disconnecting": row.disconnecting === true,
      "pairing": row.pairing === true,
      "busy": row.busy === true,
      "autoConnect": row.autoConnect === true,
      "canConnect": row.canConnect === true,
      "canDisconnect": row.canDisconnect === true,
      "canPair": row.canPair === true,
      "group": String(row.group || "")
    };
  }

  function _syncNow() {
    root._syncQueued = false;
    if (root._destroyed)
      return;

    const source = NosdCore.listModel("bluetooth.devices");
    if (!source)
      return;

    const wanted = [];
    const byKey = ({});
    let matching = 0;

    for (let i = 0; i < source.count; ++i) {
      const row = source.get(i);
      if (!row || !row.address)
        continue;
      if (root.group !== "") {
        if (row.group !== root.group)
          continue;
      } else if (row.blocked === true) {
        continue;
      }
      matching++;
      if (root.hideUnnamed && !BluetoothUi.isNamedDevice(row))
        continue;
      const normalized = root._normalizeRow(row);
      if (byKey[normalized.key])
        continue;
      byKey[normalized.key] = normalized;
      wanted.push(normalized);
    }

    if (root.groupCount !== matching)
      root.groupCount = matching;

    // 删除已消失的设备行。
    for (let i = root.count - 1; i >= 0; --i) {
      const cur = root.get(i);
      if (!cur || !byKey[cur.key])
        root.remove(i);
    }

    // 按目标顺序移动、插入并只更新有变化的字段。
    for (let target = 0; target < wanted.length; ++target) {
      const next = wanted[target];
      let at = -1;
      for (let j = target; j < root.count; ++j) {
        const cur = root.get(j);
        if (cur && cur.key === next.key) {
          at = j;
          break;
        }
      }
      if (at < 0) {
        root.insert(target, next);
        continue;
      }
      if (at !== target)
        root.move(at, target, 1);
      const current = root.get(target);
      if (!current)
        continue;
      for (const field in next) {
        if (current[field] !== next[field])
          root.setProperty(target, field, next[field]);
      }
    }

    while (root.count > wanted.length)
      root.remove(root.count - 1);
  }
}

pragma Singleton

import QtQuick
import Quickshell
import qs.Commons

/**
 * 系统监控的纯显示派生：格式化速度/内存/磁盘与阈值配色。
 * 不持有状态、不轮询、不拉起子进程；数据由 Nosd.Core 的 sysstat topic
 * 与 sysstat history ring series 直接绑定。
 */
Singleton {
  id: root

  readonly property var settings: Settings.data.systemMonitor

  readonly property color warningColor: root.settings.useCustomColors ? (root.settings.warningColor || Colors.mTertiary) : Colors.mTertiary
  readonly property color criticalColor: root.settings.useCustomColors ? (root.settings.criticalColor || Colors.mError) : Colors.mError

  readonly property int cpuWarningThreshold: root.settings.cpuWarningThreshold
  readonly property int cpuCriticalThreshold: root.settings.cpuCriticalThreshold
  readonly property int tempWarningThreshold: root.settings.tempWarningThreshold
  readonly property int tempCriticalThreshold: root.settings.tempCriticalThreshold
  readonly property int gpuWarningThreshold: root.settings.gpuWarningThreshold
  readonly property int gpuCriticalThreshold: root.settings.gpuCriticalThreshold
  readonly property int memWarningThreshold: root.settings.memWarningThreshold
  readonly property int memCriticalThreshold: root.settings.memCriticalThreshold
  readonly property int swapWarningThreshold: root.settings.swapWarningThreshold
  readonly property int swapCriticalThreshold: root.settings.swapCriticalThreshold
  readonly property int diskWarningThreshold: root.settings.diskWarningThreshold
  readonly property int diskCriticalThreshold: root.settings.diskCriticalThreshold
  readonly property int diskAvailWarningThreshold: root.settings.diskAvailWarningThreshold
  readonly property int diskAvailCriticalThreshold: root.settings.diskAvailCriticalThreshold

  // 历史图的滚动节奏与 Rust sysstat 分层采样节拍一致。
  readonly property int cpuUsageIntervalMs: 1000
  readonly property int gpuIntervalMs: 5000
  readonly property int memIntervalMs: 5000
  readonly property int networkIntervalMs: 3000
  readonly property int diskIntervalMs: 30000

  function _num(value) {
    const n = Number(value);
    return Number.isFinite(n) ? n : 0;
  }

  function _colorFor(value, warningThreshold, criticalThreshold) {
    if (_num(value) >= _num(criticalThreshold))
      return criticalColor;
    if (_num(value) >= _num(warningThreshold))
      return warningColor;
    return Colors.mPrimary;
  }

  // ---- warning / critical ---------------------------------------------------

  function cpuWarning(data) {
    return _num(data ? data.cpuUsage : 0) >= _num(cpuWarningThreshold);
  }

  function cpuCritical(data) {
    return _num(data ? data.cpuUsage : 0) >= _num(cpuCriticalThreshold);
  }

  function tempWarning(data) {
    return _num(data ? data.cpuTemp : 0) >= _num(tempWarningThreshold);
  }

  function tempCritical(data) {
    return _num(data ? data.cpuTemp : 0) >= _num(tempCriticalThreshold);
  }

  function gpuWarning(data) {
    return !!data && data.gpuAvailable === true && _num(data.gpuTemp) >= _num(gpuWarningThreshold);
  }

  function gpuCritical(data) {
    return !!data && data.gpuAvailable === true && _num(data.gpuTemp) >= _num(gpuCriticalThreshold);
  }

  function memWarning(data) {
    return _num(data ? data.memPercent : 0) >= _num(memWarningThreshold);
  }

  function memCritical(data) {
    return _num(data ? data.memPercent : 0) >= _num(memCriticalThreshold);
  }

  function swapWarning(data) {
    return _num(data ? data.swapPercent : 0) >= _num(swapWarningThreshold);
  }

  function swapCritical(data) {
    return _num(data ? data.swapPercent : 0) >= _num(swapCriticalThreshold);
  }

  function diskPercent(data, diskPath, available = false) {
    if (!data)
      return 0;
    const map = available ? data.diskAvailPercents : data.diskPercents;
    return map && map[diskPath] !== undefined ? _num(map[diskPath]) : 0;
  }

  function diskWarning(data, diskPath, available = false) {
    const value = diskPercent(data, diskPath, available);
    return available ? value <= _num(diskAvailWarningThreshold) : value >= _num(diskWarningThreshold);
  }

  function diskCritical(data, diskPath, available = false) {
    const value = diskPercent(data, diskPath, available);
    return available ? value <= _num(diskAvailCriticalThreshold) : value >= _num(diskCriticalThreshold);
  }

  // ---- colors ---------------------------------------------------------------

  function cpuColor(data) {
    return _colorFor(data ? data.cpuUsage : 0, cpuWarningThreshold, cpuCriticalThreshold);
  }

  function tempColor(data) {
    return _colorFor(data ? data.cpuTemp : 0, tempWarningThreshold, tempCriticalThreshold);
  }

  function gpuColor(data) {
    if (!data || data.gpuAvailable !== true)
      return Colors.mPrimary;
    return _colorFor(data.gpuTemp, gpuWarningThreshold, gpuCriticalThreshold);
  }

  function memColor(data) {
    return _colorFor(data ? data.memPercent : 0, memWarningThreshold, memCriticalThreshold);
  }

  function swapColor(data) {
    return _colorFor(data ? data.swapPercent : 0, swapWarningThreshold, swapCriticalThreshold);
  }

  function coreUsageColor(usage) {
    return _colorFor(usage, cpuWarningThreshold, cpuCriticalThreshold);
  }

  function diskColor(data, diskPath, available = false) {
    if (diskCritical(data, diskPath, available))
      return criticalColor;
    if (diskWarning(data, diskPath, available))
      return warningColor;
    return Colors.mPrimary;
  }

  // ---- formatters -----------------------------------------------------------

  function formatSpeed(bytesPerSecond) {
    const units = ["KB", "MB", "GB"];
    let value = _num(bytesPerSecond) / 1000;
    let unitIndex = 0;

    while (value >= 1000 && unitIndex < units.length - 1) {
      value /= 1000;
      unitIndex++;
    }

    const unit = units[unitIndex];
    const shortUnit = unit[0];
    const numStr = value < 10 ? value.toFixed(1) : Math.round(value).toString();

    return (numStr + unit).length > 5 ? numStr + shortUnit : numStr + unit;
  }

  function formatCompactSpeed(bytesPerSecond) {
    const speed = _num(bytesPerSecond);
    if (speed <= 0)
      return "0";
    const units = ["", "K", "M", "G"];
    let value = speed;
    let unitIndex = 0;
    while (value >= 1000 && unitIndex < units.length - 1) {
      value = value / 1000.0;
      unitIndex++;
    }
    // Promote at ~100 of current unit (e.g., 100k -> ~0.1M shown as 0.1M or 0M if rounded)
    if (unitIndex < units.length - 1 && value >= 100) {
      value = value / 1000.0;
      unitIndex++;
    }
    const display = Math.round(value).toString();
    return display + units[unitIndex];
  }

  function formatGigabytes(memGb) {
    const value = parseFloat(memGb);
    if (isNaN(value))
      return "0G";

    if (value < 10)
      return value.toFixed(1) + "G";
    return Math.round(value) + "G";
  }

  function formatGigabytesDisplay(memGb, maxGb = null) {
    const value = formatGigabytes(memGb === null || memGb === undefined ? 0 : memGb);
    if (maxGb !== null && maxGb !== undefined) {
      const padding = Math.max(4, formatGigabytes(maxGb).length);
      return value.padStart(padding, " ");
    }
    return value;
  }

  function formatPercentageDisplay(value, padding = false) {
    return `${Math.round(_num(value))}%`.padStart(padding ? 4 : 0, " ");
  }

  function formatDiskDisplay(data, diskPath, {
                             percent = false,
                             available = false,
                             padding = false
  } = {}) {
    if (percent) {
      const map = data ? (available ? data.diskAvailPercents : data.diskPercents) : null;
      const raw = map ? map[diskPath] : null;
      return formatPercentageDisplay(raw, padding);
    }
    const gbMap = data ? (available ? data.diskAvailableGb : data.diskUsedGb) : null;
    const sizeMap = data ? data.diskSizeGb : null;
    const rawGb = gbMap ? gbMap[diskPath] : null;
    const maxGb = padding ? (sizeMap ? sizeMap[diskPath] : null) : null;
    return formatGigabytesDisplay(rawGb, maxGb);
  }

  function formatRamDisplay(data, {
                            swap = false,
                            percent = false,
                            padding = false
  } = {}) {
    if (percent) {
      const raw = swap ? (data ? data.swapPercent : null) : (data ? data.memPercent : null);
      return formatPercentageDisplay(raw, padding);
    }
    const rawGb = swap ? (data ? data.swapGb : null) : (data ? data.memGb : null);
    const maxGb = padding ? (swap ? (data ? data.swapTotalGb : null) : (data ? data.memTotalGb : null)) : null;
    return formatGigabytesDisplay(rawGb, maxGb);
  }
}

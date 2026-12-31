pragma Singleton

import QtQuick
import Quickshell
import qs.Commons

// 纯展示与格式化助手：零 Process、零 Timer、零可变状态。
Singleton {
  id: root

  // ---------------------------------------------------------------- host

  function hostDisplayName(host) {
    const envReal = Quickshell.env("NOSD_REALNAME") || "";
    if (envReal.length > 0)
      return envReal;
    if (host && host.realName && host.realName.length > 0)
      return host.realName;
    if (host && host.username && host.username.length > 0)
      return host.username;
    const user = Quickshell.env("USER") || "";
    return user.length > 0 ? user : "User";
  }

  function hostUsername(host) {
    if (host && host.username && host.username.length > 0)
      return host.username;
    return Quickshell.env("USER") || "";
  }

  function hostLogoSource(host) {
    const name = String(host && host.osLogo || "").trim();
    if (name === "")
      return "";
    if (name.startsWith("file://") || name.startsWith("image://"))
      return name;
    try {
      const path = Quickshell.iconPath(name, "");
      if (path && path !== "" && !path.startsWith("image://"))
        return path.startsWith("file://") ? path : "file://" + path;
    } catch (e) {}
    return "image://icon/" + name;
  }

  function hostUptimeSeconds(host, nowMs) {
    if (!host)
      return 0;
    if (host.bootTimeUnixSecs > 0 && nowMs > 0)
      return Math.max(0, Math.floor(nowMs / 1000) - host.bootTimeUnixSecs);
    return Number(host.uptimeSeconds || 0);
  }

  // hardware.host 快照的宿主工具与客户端探测。
  function hostWlsunsetAvailable(host) {
    return !!host && host.wlsunsetAvailable === true;
  }

  function hostGnomeCalendarAvailable(host) {
    return !!host && host.gnomeCalendarAvailable === true;
  }

  function hostWtypeAvailable(host) {
    return !!host && host.wtypeAvailable === true;
  }

  function hostClientNames(list) {
    if (!list)
      return [];
    if (Array.isArray(list))
      return list;
    const out = [];
    for (let i = 0; i < (list.length || 0); i++)
      out.push(list[i]);
    return out;
  }

  // --------------------------------------------------------- power profile

  function powerProfileName(profile, available) {
    if (available === false)
      return "Unknown";
    switch (profile) {
    case "performance":
      return "Performance";
    case "balanced":
      return "Balanced";
    case "power-saver":
      return "Power saver";
    default:
      return "Unknown";
    }
  }

  function powerProfileIcon(profile, available) {
    if (available === false)
      return "balanced";
    switch (profile) {
    case "performance":
      return "performance";
    case "balanced":
      return "balanced";
    case "power-saver":
      return "powersaver";
    default:
      return "balanced";
    }
  }

  function powerProfileIsDefault(profile, available) {
    if (available === false)
      return true;
    return profile === "balanced";
  }

  function nextPowerProfile(profile, reverse) {
    if (reverse === true) {
      if (profile === "performance")
        return "balanced";
      if (profile === "balanced")
        return "power-saver";
      if (profile === "power-saver")
        return "performance";
      return profile;
    }
    if (profile === "performance")
      return "power-saver";
    if (profile === "balanced")
      return "performance";
    if (profile === "power-saver")
      return "balanced";
    return profile;
  }

  function powerProfileIndex(profile) {
    switch (profile) {
    case "power-saver":
      return 0;
    case "balanced":
      return 1;
    case "performance":
      return 2;
    default:
      return 1;
    }
  }

  function powerProfileFromIndex(index) {
    if (index === 0)
      return "power-saver";
    if (index === 2)
      return "performance";
    return "balanced";
  }

  // ------------------------------------------------------------ brightness

  function normalizeBacklightDevicePath(devicePath) {
    if (devicePath === undefined || devicePath === null)
      return "";
    const normalized = String(devicePath).trim();
    if (normalized === "")
      return "";
    if (normalized.startsWith("/sys/class/backlight/"))
      return normalized;
    if (normalized.indexOf("/") === -1)
      return "/sys/class/backlight/" + normalized;
    return normalized;
  }

  function getBacklightDeviceName(devicePath) {
    const normalized = normalizeBacklightDevicePath(devicePath);
    if (normalized === "")
      return "";
    const parts = normalized.split("/");
    while (parts.length > 0 && parts[parts.length - 1] === "")
      parts.pop();
    return parts.length > 0 ? parts[parts.length - 1] : "";
  }

  function mappedBacklightDevice(mappings, outputName) {
    const normalizedOutput = String(outputName || "").trim();
    if (normalizedOutput === "")
      return "";
    const list = mappings || [];
    for (let i = 0; i < list.length; i++) {
      const mapping = list[i];
      if (!mapping || typeof mapping !== "object")
        continue;
      if (String(mapping.output || "").trim() === normalizedOutput)
        return normalizeBacklightDevicePath(mapping.device || "");
    }
    return "";
  }

  function updatedBacklightMappings(mappings, outputName, devicePath) {
    const normalizedOutput = String(outputName || "").trim();
    if (normalizedOutput === "")
      return mappings || [];
    const normalizedDevicePath = normalizeBacklightDevicePath(devicePath);
    const list = mappings || [];
    const nextMappings = [];
    let replaced = false;
    for (let i = 0; i < list.length; i++) {
      const mapping = list[i];
      if (!mapping || typeof mapping !== "object")
        continue;
      const mappingOutput = String(mapping.output || "").trim();
      const mappingDevice = normalizeBacklightDevicePath(mapping.device || "");
      if (mappingOutput === "" || mappingDevice === "")
        continue;
      if (mappingOutput === normalizedOutput) {
        if (!replaced && normalizedDevicePath !== "") {
          nextMappings.push({
            "output": normalizedOutput,
            "device": normalizedDevicePath
          });
        }
        replaced = true;
      } else {
        nextMappings.push({
          "output": mappingOutput,
          "device": mappingDevice
        });
      }
    }
    if (!replaced && normalizedDevicePath !== "") {
      nextMappings.push({
        "output": normalizedOutput,
        "device": normalizedDevicePath
      });
    }
    return nextMappings;
  }

  function brightnessRows(model) {
    const rows = [];
    if (!model)
      return rows;
    if (typeof model.count === "number" && typeof model.get === "function") {
      for (let i = 0; i < model.count; i++) {
        const row = model.get(i);
        if (row)
          rows.push(row);
      }
      return rows;
    }
    if (Array.isArray(model))
      return model.slice();
    return rows;
  }

  function ddcRows(brightnessData) {
    const list = brightnessData && Array.isArray(brightnessData.ddc) ? brightnessData.ddc : [];
    return list;
  }

  function _backlightDescriptor(row) {
    if (!row)
      return null;
    return {
      "kind": "backlight",
      "method": "internal",
      "device": row.device || row.key || "",
      "path": row.path || "",
      "brightness": Number(row.brightness || 0),
      "percent": Number(row.percent || 0),
      "brightnessControlAvailable": true
    };
  }

  function _ddcDescriptor(row) {
    if (!row)
      return null;
    return {
      "kind": "ddc",
      "method": "ddcutil",
      "device": row.device || ("ddc:" + (row.bus || "")),
      "bus": row.bus || "",
      "model": row.model || "",
      "connector": row.connector || "",
      "brightness": Number(row.brightness || 0),
      "percent": Number(row.percent || 0),
      "brightnessControlAvailable": true
    };
  }

  function brightnessDeviceForScreen(model, brightnessData, outputName, mappings, enableDdc) {
    if (enableDdc === true) {
      const ddcs = ddcRows(brightnessData);
      for (let i = 0; i < ddcs.length; i++) {
        const monitor = ddcs[i];
        if (monitor && monitor.connector === outputName)
          return _ddcDescriptor(monitor);
      }
    }
    const rows = brightnessRows(model);
    if (rows.length === 0)
      return null;
    const mapped = mappedBacklightDevice(mappings, outputName);
    let chosen = null;
    if (mapped !== "") {
      const mappedName = getBacklightDeviceName(mapped);
      for (let i = 0; i < rows.length; i++) {
        const row = rows[i];
        if (!row)
          continue;
        if (row.device === mapped || row.key === mapped || row.name === mapped || (row.path && (row.path === mapped || getBacklightDeviceName(row.path) === mappedName))) {
          chosen = row;
          break;
        }
      }
    }
    if (!chosen && brightnessData && brightnessData.device) {
      for (let i = 0; i < rows.length; i++) {
        const row = rows[i];
        if (row && (row.device === brightnessData.device || row.key === brightnessData.device)) {
          chosen = row;
          break;
        }
      }
    }
    if (!chosen)
      chosen = rows[0];
    return _backlightDescriptor(chosen);
  }

  function brightnessTargets(model, brightnessData, enableDdc) {
    const targets = [];
    const rows = brightnessRows(model);
    for (let i = 0; i < rows.length; i++) {
      const descriptor = _backlightDescriptor(rows[i]);
      if (descriptor && descriptor.device !== "")
        targets.push(descriptor);
    }
    if (enableDdc === true) {
      const ddcs = ddcRows(brightnessData);
      for (let i = 0; i < ddcs.length; i++) {
        const descriptor = _ddcDescriptor(ddcs[i]);
        if (descriptor && descriptor.device !== "")
          targets.push(descriptor);
      }
    }
    return targets;
  }

  function brightnessDeviceMap(model, brightnessData, enableDdc) {
    const map = {};
    const targets = brightnessTargets(model, brightnessData, enableDdc);
    for (let i = 0; i < targets.length; i++) {
      const target = targets[i];
      map[target.device] = target.brightness;
    }
    return map;
  }

  function changedBrightness(previousMap, nextMap) {
    if (!nextMap)
      return null;
    const prev = previousMap || {};
    let changed = null;
    for (const key in nextMap) {
      if (Object.prototype.hasOwnProperty.call(nextMap, key)) {
        if (prev[key] !== undefined && Math.abs(Number(prev[key]) - Number(nextMap[key])) > 0.0001)
          changed = Number(nextMap[key]);
      }
    }
    return changed;
  }

  function brightnessIcon(brightness) {
    return brightness <= 0.5 ? "brightness-low" : "brightness-high";
  }

  function formatBytes(bytes) {
    const n = Number(bytes || 0);
    if (!isFinite(n) || n <= 0)
      return "0 B";
    const units = ["B", "KiB", "MiB", "GiB", "TiB"];
    let value = n;
    let index = 0;
    while (value >= 1024 && index < units.length - 1) {
      value /= 1024;
      index++;
    }
    const digits = value >= 100 || index === 0 ? 0 : 1;
    return value.toFixed(digits) + " " + units[index];
  }

  // --------------------------------------------------------------- battery

  function _normalizeBatteryRow(row) {
    if (!row)
      return null;
    const pct = Number(row.percentage || 0);
    const stateName = String(row.stateName || "unknown");
    return {
      "key": row.key || "",
      "nativePath": row.nativePath || row.key || "",
      "model": row.model || "",
      "vendor": row.vendor || "",
      "type": row.type !== undefined ? row.type : 2,
      "isPresent": row.isPresent === true,
      "isReady": row.isReady === true,
      "percentage": pct / 100.0,
      "percent": Math.round(pct),
      "state": Number(row.state || 0),
      "stateName": stateName,
      "charging": row.charging === true,
      "pluggedIn": stateName === "fully-charged" || stateName === "pending-charge",
      "timeToEmpty": Number(row.timeToEmpty || 0),
      "timeToFull": Number(row.timeToFull || 0),
      "changeRate": Number(row.changeRate !== undefined ? row.changeRate : (row.energyRate || 0)),
      "energyRate": Number(row.energyRate || 0),
      "iconName": row.iconName || "",
      "isLaptopBattery": row.isLaptopBattery === true,
      "healthSupported": row.healthSupported === true,
      "healthPercentage": Number(row.healthPercentage || 0),
      "isBluetooth": false,
      "batteryAvailable": false,
      "connected": false
    };
  }

  function batteryLaptopDevices(model) {
    const rows = [];
    if (model && typeof model.count === "number" && typeof model.get === "function") {
      for (let i = 0; i < model.count; i++) {
        const device = _normalizeBatteryRow(model.get(i));
        if (device)
          rows.push(device);
      }
    }
    rows.sort((x, y) => {
      if (String(x.nativePath).includes("DisplayDevice"))
        return -1;
      if (String(y.nativePath).includes("DisplayDevice"))
        return 1;
      return String(x.nativePath).localeCompare(String(y.nativePath), undefined, {
        "numeric": true
      });
    });
    return rows;
  }

  function primaryBatteryDevice(model, batteryData) {
    if (!batteryData || batteryData.available !== true)
      return null;
    if (batteryData.isPresent === true && batteryData.display) {
      const device = _normalizeBatteryRow(batteryData.display);
      const stateName = String(batteryData.stateName || "unknown");
      device.nativePath = "DisplayDevice";
      device.key = batteryData.displayKey || device.key;
      device.isPresent = true;
      device.isReady = batteryData.isReady === true;
      device.percentage = Number(batteryData.percentage || 0) / 100.0;
      device.percent = Math.round(Number(batteryData.percentage || 0));
      device.state = Number(batteryData.state || 0);
      device.stateName = stateName;
      device.charging = batteryData.charging === true;
      device.pluggedIn = stateName === "fully-charged" || stateName === "pending-charge";
      device.timeToEmpty = Number(batteryData.timeToEmpty || 0);
      device.timeToFull = Number(batteryData.timeToFull || 0);
      device.changeRate = Number(batteryData.changeRate !== undefined ? batteryData.changeRate : (batteryData.energyRate || 0));
      device.energyRate = Number(batteryData.energyRate || 0);
      device.iconName = batteryData.iconName || "";
      device.isLaptopBattery = true;
      device.healthSupported = batteryData.healthSupported === true;
      device.healthPercentage = Number(batteryData.healthPercentage || 0);
      return device;
    }
    const devices = batteryLaptopDevices(model);
    return devices.length > 0 ? devices[0] : null;
  }

  function bluetoothBatteryDevices(model, rev) {
    const list = [];
    if (!model || typeof model.count !== "number")
      return list;
    if (rev !== undefined && rev < 0)
      return list;
    for (let i = 0; i < model.count; i++) {
      const row = model.get(i);
      if (!row || row.connected !== true)
        continue;
      const battery = row.battery;
      if (typeof battery !== "number" || battery < 0)
        continue;
      const address = row.address || "";
      const path = row.path || address;
      const name = row.displayName || row.name || address;
      list.push({
        "key": path,
        "nativePath": path,
        "address": address,
        "model": name,
        "name": name,
        "vendor": "",
        "type": 0,
        "isPresent": true,
        "isReady": true,
        "percentage": battery / 100.0,
        "percent": Math.round(battery),
        "state": 0,
        "stateName": "unknown",
        "charging": false,
        "pluggedIn": false,
        "timeToEmpty": 0,
        "timeToFull": 0,
        "changeRate": 0,
        "energyRate": 0,
        "iconName": "",
        "isLaptopBattery": false,
        "healthSupported": false,
        "healthPercentage": 0,
        "isBluetooth": true,
        "batteryAvailable": true,
        "battery": battery / 100.0,
        "connected": true
      });
    }
    return list;
  }

  function findBatteryDevice(model, batteryData, bluetoothModel, bluetoothRev, selector) {
    const primary = primaryBatteryDevice(model, batteryData);
    if (!selector || selector === "__default__" || selector === "DisplayDevice")
      return primary;
    const devices = batteryLaptopDevices(model);
    for (let i = 0; i < devices.length; i++) {
      if (devices[i].nativePath === selector || devices[i].key === selector)
        return devices[i];
    }
    const bluetooth = bluetoothBatteryDevices(bluetoothModel, bluetoothRev);
    for (let i = 0; i < bluetooth.length; i++) {
      if (bluetooth[i].nativePath === selector || bluetooth[i].address === selector || bluetooth[i].key === selector)
        return bluetooth[i];
    }
    return null;
  }

  function primaryAnyBattery(model, batteryData, bluetoothModel, bluetoothRev) {
    const laptop = primaryBatteryDevice(model, batteryData);
    if (laptop)
      return laptop;
    const bluetooth = bluetoothBatteryDevices(bluetoothModel, bluetoothRev);
    return bluetooth.length > 0 ? bluetooth[0] : null;
  }

  function batteryDeviceModel(model) {
    const result = [{
      "key": "__default__",
      "name": I18n.tr("bar.battery.device-default")
    }];
    const devices = batteryLaptopDevices(model);
    for (let i = 0; i < devices.length; i++) {
      const device = devices[i];
      if (!device || !device.isLaptopBattery)
        continue;
      result.push({
        "key": device.nativePath || device.key || "",
        "name": device.model || device.nativePath || I18n.tr("common.unknown")
      });
    }
    return result;
  }

  function isBatteryPresent(device) {
    if (!device)
      return false;
    if (device.isBluetooth)
      return device.connected === true;
    if (device.isPresent !== undefined)
      return device.isPresent === true;
    return device.isReady === true;
  }

  function isBatteryReady(device) {
    if (!isBatteryPresent(device))
      return false;
    if (device.isBluetooth)
      return device.battery !== undefined;
    return device.isReady === true;
  }

  function batteryPercentage(device) {
    if (!device)
      return -1;
    if (device.isBluetooth)
      return Math.round((device.battery || 0) * 100);
    return Math.round((device.percentage || 0) * 100);
  }

  function isBatteryCharging(device) {
    if (!device || device.isBluetooth)
      return false;
    return device.charging === true;
  }

  function isBatteryPluggedIn(device) {
    if (!device || device.isBluetooth)
      return false;
    return device.pluggedIn === true;
  }

  function isBatteryCritical(device, criticalThreshold) {
    if (!device || isBatteryCharging(device) || isBatteryPluggedIn(device))
      return false;
    return batteryPercentage(device) <= criticalThreshold;
  }

  function isBatteryLow(device, warningThreshold, criticalThreshold) {
    if (!device || isBatteryCharging(device) || isBatteryPluggedIn(device))
      return false;
    const pct = batteryPercentage(device);
    return pct <= warningThreshold && pct > criticalThreshold;
  }

  function batteryDeviceName(device, laptopCount) {
    if (!isBatteryReady(device))
      return "";
    if (!device.isBluetooth && device.isLaptopBattery) {
      if (laptopCount > 1 && device.nativePath) {
        if (device.nativePath === "DisplayDevice")
          return I18n.tr("battery.all-batteries");
        const match = String(device.nativePath).match(/(\d+)$/);
        if (match)
          return I18n.tr("common.battery") + " " + (parseInt(match[1], 10) + 1);
      }
      return I18n.tr("common.battery");
    }
    if (device.isBluetooth && device.name)
      return device.name;
    if (device.model)
      return device.model;
    return "";
  }

  function batteryIcon(percent, charging, pluggedIn, isReady) {
    if (!isReady)
      return "battery-exclamation";
    if (charging)
      return "battery-charging";
    if (pluggedIn)
      return "battery-charging-2";

    const icons = [{
      "threshold": 86,
      "icon": "battery-4"
    }, {
      "threshold": 56,
      "icon": "battery-3"
    }, {
      "threshold": 31,
      "icon": "battery-2"
    }, {
      "threshold": 11,
      "icon": "battery-1"
    }, {
      "threshold": 0,
      "icon": "battery"
    }];

    const match = icons.find(tier => percent >= tier.threshold);
    return match ? match.icon : "battery-off";
  }

  function batteryRateText(device) {
    if (!device || device.changeRate === undefined)
      return "";
    const rate = Math.abs(device.changeRate);
    if (device.timeToFull > 0) {
      return I18n.tr("battery.charging-rate", {
        "rate": rate.toFixed(2)
      });
    } else if (device.timeToEmpty > 0) {
      return I18n.tr("battery.discharging-rate", {
        "rate": rate.toFixed(2)
      });
    }
    return "";
  }

  function batteryTimeRemainingText(device) {
    if (!isBatteryReady(device))
      return I18n.tr("battery.no-battery-detected");
    if (isBatteryPluggedIn(device)) {
      return I18n.tr("battery.plugged-in");
    } else if (device.timeToFull > 0) {
      return I18n.tr("battery.time-until-full", {
        "time": Time.formatVagueHumanReadableDuration(device.timeToFull)
      });
    } else if (device.timeToEmpty > 0) {
      return I18n.tr("battery.time-left", {
        "time": Time.formatVagueHumanReadableDuration(device.timeToEmpty)
      });
    }
    return I18n.tr("common.idle");
  }
}

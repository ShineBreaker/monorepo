pragma Singleton

import Nosd.Core 1.0
import QtQuick
import Quickshell
import qs.Commons
import qs.Services.Compositor

/**
 * 成像域的纯 UI 胶水：不持有缓存、不开进程、不轮询。
 * 缩略图/大图/预模糊/通知图标全部委托 nosd-daemon 的 imaging.* RPC。
 */
Singleton {
  id: root

  property bool initialized: false
  property bool blurToolAvailable: false

  readonly property var basicImageFilters: ["*.jpg", "*.jpeg", "*.png", "*.gif", "*.bmp"]
  readonly property var imageFilters: ["*.jpg", "*.jpeg", "*.png", "*.webp", "*.bmp"]

  readonly property string notificationsDir: Settings.cacheDir + "images/notifications/"

  signal thumbnailReady(var payload)
  property int thumbnailRevision: 0

  property bool _bootPruned: false
  property var _pendingPrune: null

  Component.onCompleted: _syncConnected()

  Connections {
    target: NosdCore
    function onConnectedChanged() {
      root._syncConnected();
      if (NosdCore.connected) {
        root._runBootPrune();
        root._flushPendingPrune();
      }
    }
  }

  function _syncConnected() {
    const connected = NosdCore.connected === true;
    root.initialized = connected;
    root.blurToolAvailable = connected;
  }

  Connections {
    target: NosdCore.topic("imaging")
    function onEventReceived(name, payload) {
      if (name === "thumbnail_ready") {
        root.thumbnailRevision = root.thumbnailRevision + 1;
        root.thumbnailReady(payload || ({}));
      }
    }
  }

  function init() {
    _syncConnected();
    _runBootPrune();
  }

  function _runBootPrune() {
    if (root._bootPruned || !NosdCore.connected)
      return;
    root._bootPruned = true;
    // 非通知缓存：15 天过期 + 2 GiB 上限；通知缓存由 NotificationService
    // 带着行引用集合单独走 imaging.prune_notifications。
    NosdCore.call("imaging.prune_cache", {
      "maxAgeDays": 15,
      "maxBytes": 2147483648
    }, function (ok, result, error) {
      if (!ok)
        Logger.w("ImagingUi", "prune_cache failed: " + (error || "unknown error"));
    });
  }

  // Check if a file format needs conversion (not natively supported by Qt)
  function needsConversion(filePath) {
    const ext = "*." + filePath.toLowerCase().split('.').pop();
    return !root.basicImageFilters.includes(ext);
  }

  function wallpaperDecodeSize(screenName, logicalWidth, logicalHeight) {
    const scale = CompositorUi.getDisplayScale(screenName);
    return Qt.size(Math.max(1, Math.round(logicalWidth * scale)), Math.max(1, Math.round(logicalHeight * scale)));
  }

  function _callThumbnail(sourcePath, width, height, fit, kind, callback) {
    if (!sourcePath || sourcePath === "") {
      callback("", false);
      return;
    }
    if (!NosdCore.connected) {
      callback(sourcePath, false);
      return;
    }
    NosdCore.call("imaging.thumbnail", {
      "path": sourcePath,
      "width": Math.max(1, Math.round(width)),
      "height": Math.max(1, Math.round(height)),
      "fit": fit,
      "kind": kind
    }, function (ok, result, error) {
      if (!ok || !result || !result.cachePath) {
        Logger.w("ImagingUi", "thumbnail failed for " + sourcePath + ": " + (error || "unknown error"));
        callback(sourcePath, false);
        return;
      }
      callback(result.cachePath, true);
    });
  }

  function getThumbnail(sourcePath, callback) {
    _callThumbnail(sourcePath, 384, 384, "cover", "thumb", callback);
  }

  function getLarge(sourcePath, width, height, callback) {
    if (!sourcePath || sourcePath === "") {
      callback("", false);
      return;
    }
    if (Settings.data.wallpaper.useOriginalImages && !needsConversion(sourcePath)) {
      callback(sourcePath, false);
      return;
    }
    _callThumbnail(sourcePath, width, height, "cover", "large", callback);
  }

  function getBlurred(sourcePath, width, height, callback) {
    if (!sourcePath || sourcePath === "") {
      callback("", false);
      return;
    }
    if (!NosdCore.connected) {
      callback("", false);
      return;
    }
    const overrideSigma = Settings.data.wallpaper.blurSigma;
    const sigma = overrideSigma > 0 ? overrideSigma : 0.03 * Math.min(width, height);
    NosdCore.call("imaging.blur", {
      "path": sourcePath,
      "width": Math.max(1, Math.round(width)),
      "height": Math.max(1, Math.round(height)),
      "sigma": sigma
    }, function (ok, result, error) {
      if (!ok || !result || !result.cachePath) {
        Logger.w("ImagingUi", "blur failed for " + sourcePath + ": " + (error || "unknown error"));
        callback("", false);
        return;
      }
      callback(result.cachePath, true);
    });
  }

  function clearLarge() {
    NosdCore.call("imaging.clear_cache", {
      "scope": "large"
    }, function (ok, result, error) {
      if (!ok)
        Logger.w("ImagingUi", "clear_cache failed: " + (error || "unknown error"));
    });
  }

  function clearAll() {
    NosdCore.call("imaging.clear_cache", {
      "scope": "all"
    });
  }

  // Notification cache lifecycle -------------------------------------------
  // Bare normalized path used as the row key and daemon target.
  function notificationPath(path) {
    if (!path)
      return "";
    return String(path).replace(/^file:\/\//, "").replace(/\/{2,}/g, "/");
  }

  function isCachedNotificationImage(cachedImage) {
    const path = notificationPath(cachedImage);
    return path.startsWith(notificationPath(notificationsDir));
  }

  // Cache a temporary notification image; persistent files and image://
  // URIs are rendered directly without a cache copy.
  function getNotificationIcon(imageUri, appName, summary, callback) {
    if (!imageUri || imageUri === "") {
      callback("", false);
      return;
    }
    const filePath = imageUri.startsWith("file://") ? imageUri.substring(7) : imageUri;
    const isFileUri = imageUri.startsWith("/") || imageUri.startsWith("file://");
    if (!isFileUri || !filePath.startsWith("/tmp/")) {
      callback(imageUri, false);
      return;
    }
    if (!NosdCore.connected) {
      callback("", false);
      return;
    }
    NosdCore.call("imaging.cache_notification_icon", {
      "path": filePath,
      "uri": imageUri,
      "owner": imageUri
    }, function (ok, result, error) {
      if (!ok || !result || !result.cachePath) {
        Logger.w("ImagingUi", "cache_notification_icon failed: " + (error || "unknown error"));
        callback("", false);
        return;
      }
      callback(result.cachePath, true);
    });
  }

  function releaseNotificationImage(filePath) {
    const path = notificationPath(filePath);
    if (!path || !path.startsWith(notificationPath(notificationsDir)))
      return;
    NosdCore.call("imaging.release_notification_icon", {
      "cachePath": path
    }, function (ok, result, error) {
      if (!ok)
        Logger.w("ImagingUi", "release_notification_icon failed: " + (error || "unknown error"));
    });
  }

  function _flushPendingPrune() {
    const pending = root._pendingPrune;
    root._pendingPrune = null;
    if (pending)
      root.pruneNotifications(pending.protect, pending.callback);
  }

  // Prune aged/orphan notification PNGs and report protected paths whose
  // files are gone so history rows can fall back to their original image.
  function pruneNotifications(protectPaths, callback) {
    if (!NosdCore.connected) {
      root._pendingPrune = {
        "protect": protectPaths || [],
        "callback": callback
      };
      return;
    }
    NosdCore.call("imaging.prune_notifications", {
      "maxAgeDays": 15,
      "protect": protectPaths || []
    }, function (ok, result, error) {
      if (!ok || !result) {
        if (error)
          Logger.w("ImagingUi", "prune_notifications failed: " + error);
        if (callback)
          callback([]);
        return;
      }
      if (callback)
        callback(result.missing || []);
    });
  }
}

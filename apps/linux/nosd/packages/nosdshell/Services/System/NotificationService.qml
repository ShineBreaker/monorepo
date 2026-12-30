pragma Singleton

import Nosd.Core 1.0
import QtQuick
import QtQuick.Window
import Quickshell
import Quickshell.Io
import Quickshell.Services.Notifications
import Quickshell.Wayland
import "../../Helpers/sha256.js" as Checksum
import qs.Commons
import qs.Services.Media
import qs.Services.Power
import qs.Services.System
import qs.Services.UI

Singleton {
  id: root

  // Configuration
  // DDE shows one bubble at a time and queues the rest (DESIGN §3.6,
  // notifications.maxVisible default 1).
  readonly property int maxPopups: Math.max(1, Settings.data.notifications?.maxVisible)
  // 历史与规则由 nosd-daemon notifications.* 域持久化；这里只保留弹窗模型。
  property real lastSeenTs: 0
  // Persisted via Settings (notifications.doNotDisturb); startup takes the setting value.
  property bool doNotDisturb: false
  // True while applying the persisted value at startup (skips writeback + toggle toast).
  property bool _syncingDnd: false

  // Models
  property ListModel popupModel: ListModel {}
  readonly property var historyModel: NosdCore.listModel("notifications.history")
  readonly property var notificationsState: NosdCore.topic("notifications.state").data
  property bool _historyPruneDone: false
  // 通知入历史尚未落盘时到达的缓存图更新，等历史行出现后补写。
  property var pendingHistoryImages: ({})

  NosdSubscription {
    topics: ["notifications.state", "notifications.history"]
    active: true
  }

  // Internal state
  property var popupState: ({}) // Maps internal ID to {notification, watcher, cachedActions, metadata}
  property var quickshellIdToInternalId: ({})

  // Rate limiting for notification sounds (minimum 100ms between sounds)
  property var lastSoundTime: 0
  readonly property int minSoundInterval: 100

  // Notification server
  property var notificationServerLoader: null
  // Applied state of the server toggle — the server must NOT be re-created on
  // every Settings save: destroy() is a deferred delete, so a same-tick
  // destroy+create makes the new server request org.freedesktop.Notifications
  // while the dying one still owns it, and the request is denied (cua P4).
  // A rapid off->on pair can queue more than one destroy, so _serversDestroying
  // counts them and the last onDestroyed() re-creates.
  property bool _serverInitialized: false
  property bool _serverEnabled: false
  property int _serversDestroying: 0

  Component {
    id: notificationServerComponent
    NotificationServer {
      keepOnReload: false
      imageSupported: true
      actionsSupported: true
      onNotification: notification => handleNotification(notification)
    }
  }

  Component {
    id: notificationWatcherComponent
    Connections {
      property var targetNotification
      property var targetDataId
      target: targetNotification

      function onSummaryChanged() {
        updateNotificationFromObject(targetDataId);
      }
      function onBodyChanged() {
        updateNotificationFromObject(targetDataId);
      }
      function onAppNameChanged() {
        updateNotificationFromObject(targetDataId);
      }
      function onUrgencyChanged() {
        updateNotificationFromObject(targetDataId);
      }
      function onAppIconChanged() {
        updateNotificationFromObject(targetDataId);
      }
      function onImageChanged() {
        updateNotificationFromObject(targetDataId);
      }
      function onActionsChanged() {
        updateNotificationFromObject(targetDataId);
      }
    }
  }

  function updateNotificationServer() {
    const wantEnabled = Settings.isLoaded && Settings.data.notifications.enabled !== false;
    if (root._serverInitialized && wantEnabled === root._serverEnabled) {
      return;
    }
    root._serverInitialized = true;
    root._serverEnabled = wantEnabled;

    const oldServer = notificationServerLoader;
    notificationServerLoader = null;
    if (oldServer) {
      // Wait for destroyed() before re-creating so the old server releases
      // the bus name first (deferred delete).
      root._serversDestroying++;
      oldServer.destroyed.connect(root.onOldServerDestroyed);
      oldServer.destroy();
      return;
    }
    if (wantEnabled && root._serversDestroying === 0) {
      createNotificationServer();
    }
  }

  function onOldServerDestroyed() {
    root._serversDestroying--;
    if (root._serversDestroying === 0) {
      createNotificationServer();
    }
  }

  function createNotificationServer() {
    if (!root._serverEnabled || root.notificationServerLoader) {
      return;
    }
    root.notificationServerLoader = notificationServerComponent.createObject(root);
  }

  Component.onCompleted: {
    if (Settings.isLoaded) {
      updateNotificationServer();
    }

    // 缓存文件释放前的行引用门控由本单例的 releaseCachedImage /
    // isCachedImageInUse 负责，daemon 仅执行 release RPC。

    // Load state from ShellState
    Qt.callLater(() => {
      if (typeof ShellState !== 'undefined' && ShellState.isLoaded) {
        loadState();
      }
      root._maybePruneHistory();
    });
  }

  Connections {
    target: typeof ShellState !== 'undefined' ? ShellState : null
    function onIsLoadedChanged() {
      if (ShellState.isLoaded) {
        loadState();
      }
    }
  }

  Connections {
    target: Settings
    function onSettingsLoaded() {
      _syncingDnd = true;
      root.doNotDisturb = Settings.data.notifications?.doNotDisturb;
      _syncingDnd = false;
      updateNotificationServer();
      root._syncDndToDaemon();
    }
    function onSettingsSaved() {
      updateNotificationServer();
    }
  }

  // Follow Settings writes from UI (DND switch writes Settings directly).
  // Writeback in onDoNotDisturbChanged covers the IPC path.
  Connections {
    target: Settings.data.notifications
    function onDoNotDisturbChanged() {
      const v = Settings.data.notifications?.doNotDisturb;
      if (root.doNotDisturb === v)
        return;
      root._syncingDnd = true;
      root.doNotDisturb = v;
      root._syncingDnd = false;
    }
  }

  Connections {
    target: NosdCore
    function onConnectedChanged() {
      if (NosdCore.connected) {
        root._syncDndToDaemon();
        root._maybePruneHistory();
      }
    }
  }

  Connections {
    target: NosdCore.topic("notifications.history")
    function onReadyChanged() {
      root._maybePruneHistory();
    }
    function onRevChanged() {
      root._maybePruneHistory();
      root.flushPendingHistoryImages();
    }
  }

  Connections {
    target: root.historyModel
    function onCountChanged() {
      root.flushPendingHistoryImages();
    }
    function onModelReset() {
      root.flushPendingHistoryImages();
    }
  }

  function _syncDndToDaemon() {
    if (!NosdCore.connected)
      return;
    NosdCore.call("notifications.set_dnd", {
      "dnd": root.doNotDisturb === true
    });
  }

  function _maybePruneHistory() {
    if (root._historyPruneDone || !NosdCore.connected)
      return;
    if (!NosdCore.topic("notifications.history").ready)
      return;
    root._historyPruneDone = true;
    Qt.callLater(function () {
      if (!root)
        return;
      const protectedPaths = [];
      for (var i = 0; i < root.historyModel.count; i++) {
        const cachedImage = root.historyModel.get(i).cachedImage || "";
        if (!cachedImage || (!cachedImage.startsWith("file://") && !cachedImage.startsWith("/")))
          continue;
        if (!root.isCachedNotificationImage(cachedImage))
          continue;
        const cachedPath = root.cachedImageToPath(cachedImage);
        if (protectedPaths.indexOf(cachedPath) < 0)
          protectedPaths.push(cachedPath);
      }
      ImagingUi.pruneNotifications(protectedPaths, function (missingPaths) {
        if (!missingPaths || missingPaths.length === 0)
          return;
        const missing = {};
        for (const path of missingPaths)
          missing[root.cachedImageToPath(path)] = true;
        for (var j = 0; j < root.historyModel.count; j++) {
          const row = root.historyModel.get(j);
          const cached = row.cachedImage || "";
          if (cached && root.isCachedNotificationImage(cached) && missing[root.cachedImageToPath(cached)]) {
            NosdCore.call("notifications.replace_cached_image", {
              "id": row.id,
              "cachedImage": row.originalImage || ""
            });
          }
        }
      });
    });
  }

  function currentRules() {
    const raw = root.notificationsState.rules;
    const rules = [];
    if (!raw)
      return rules;
    for (let i = 0; i < raw.length; i++)
      rules.push(raw[i]);
    return rules;
  }

  function evaluateRule(appName, summary, body) {
    const haystack = [appName || "", summary || "", body || ""].join(" ");
    const rules = root.currentRules();
    for (let i = 0; i < rules.length; i++) {
      const r = rules[i];
      const pattern = (r.pattern || "").trim();
      if (pattern === "")
        continue;
      let matched = false;
      if (pattern.length >= 3 && pattern.startsWith("/") && pattern.endsWith("/")) {
        try {
          matched = new RegExp(pattern.slice(1, -1)).test(haystack);
        } catch (e) {
          Logger.w("Notifications", "Invalid rule regex:", pattern, e);
        }
      } else if (pattern.includes("*")) {
        try {
          const reStr = pattern.replace(/[.+?^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*");
          matched = new RegExp(reStr, "i").test(haystack);
        } catch (e) {
          matched = haystack.toLowerCase().includes(pattern.toLowerCase());
        }
      } else {
        matched = haystack.toLowerCase().includes(pattern.toLowerCase());
      }
      if (matched) {
        const a = (r.action || "block").toLowerCase();
        if (a === "mute" || a === "hide")
          return a;
        if (a === "silence")
          return "hide";
        return "block";
      }
    }
    return null;
  }

  // Helper function to generate content-based ID for deduplication
  function getContentId(summary, body, appName) {
    return Checksum.sha256(JSON.stringify({
                                            "summary": summary || "",
                                            "body": body || "",
                                            "app": appName || ""
                                          }));
  }

  // Main handler
  function handleNotification(notification) {
    const quickshellId = notification.id;
    const data = createData(notification);

    const ruleAction = root.evaluateRule(data.appName, data.summary, data.body);
    if (ruleAction === "block")
      return;
    if (ruleAction === "hide") {
      trySaveToHistory(data, notification);
      return;
    }

    trySaveToHistory(data, notification);

    if (root.doNotDisturb || PerformanceModeState.performanceMode)
      return;

    // Check if this is a replacement notification
    const existingInternalId = quickshellIdToInternalId[quickshellId];
    if (existingInternalId && popupState[existingInternalId]) {
      updatePopup(existingInternalId, notification, data);
      return;
    }

    // Check for duplicate content
    const duplicateId = findDuplicateNotification(data);
    if (duplicateId) {
      removePopup(duplicateId);
    }

    // Add new notification
    addPopup(quickshellId, notification, data);
    if (ruleAction !== "mute")
      playNotificationSound(data.urgency, data.appName);
  }

  function playNotificationSound(urgency, appName) {
    if (!SoundService.multimediaAvailable) {
      return;
    }
    if (!Settings.data.notifications?.sounds?.enabled) {
      return;
    }
    if (AudioService.muted) {
      return;
    }
    if (appName) {
      const excludedApps = Settings.data.notifications.sounds.excludedApps || "";
      if (excludedApps.trim() !== "") {
        const excludedList = excludedApps.toLowerCase().split(',').map(app => app.trim());
        const normalizedName = appName.toLowerCase();

        if (excludedList.includes(normalizedName)) {
          Logger.i("NotificationService", `Skipping sound for excluded app: ${appName}`);
          return;
        }
      }
    }

    // Get the sound file for this urgency level
    const soundFile = getNotificationSoundFile(urgency);
    if (!soundFile || soundFile.trim() === "") {
      // No sound file configured for this urgency level
      Logger.i("NotificationService", `No sound file configured for urgency ${urgency}`);
      return;
    }

    // Rate limiting - prevent sound spam
    const now = Date.now();
    if (now - lastSoundTime < minSoundInterval) {
      return;
    }
    lastSoundTime = now;

    // Play sound using existing SoundService
    const volume = Settings.data.notifications?.sounds?.volume;
    SoundService.playSound(soundFile, {
                             volume: volume,
                             fallback: false,
                             repeat: false
                           });
  }

  // Get the appropriate sound file path for a given urgency level
  function getNotificationSoundFile(urgency) {
    const settings = Settings.data.notifications?.sounds;
    if (!settings) {
      return "";
    }

    // Default sound file path
    const defaultSoundFile = Quickshell.shellDir + "/Assets/Sounds/notification-generic.wav";

    // If separate sounds is disabled, always use normal sound for all urgencies
    if (!settings.separateSounds) {
      const soundFile = settings.normalSoundFile;
      if (soundFile && soundFile.trim() !== "") {
        return soundFile;
      }
      // Return default if no sound file configured
      return defaultSoundFile;
    }

    // Map urgency levels to sound file keys (when separate sounds is enabled)
    let soundKey;
    switch (urgency) {
    case 0:
      soundKey = "lowSoundFile";
      break;
    case 1:
      soundKey = "normalSoundFile";
      break;
    case 2:
      soundKey = "criticalSoundFile";
      break;
    default:
      // Default to normal urgency for invalid values
      soundKey = "normalSoundFile";
      break;
    }

    const soundFile = settings[soundKey];
    if (soundFile && soundFile.trim() !== "") {
      return soundFile;
    }

    // Return default sound file if none configured for this urgency level
    return defaultSoundFile;
  }

  function updatePopup(internalId, notification, data) {
    const index = findPopupIndex(internalId);
    if (index < 0)
      return;
    const existing = popupModel.get(index);
    const oldTimestamp = existing.timestamp;
    const oldProgress = existing.progress;

    // Update properties (keeping original timestamp and progress)
    popupModel.setProperty(index, "summary", data.summary);
    popupModel.setProperty(index, "summaryMarkdown", data.summaryMarkdown);
    popupModel.setProperty(index, "body", data.body);
    popupModel.setProperty(index, "bodyMarkdown", data.bodyMarkdown);
    popupModel.setProperty(index, "appName", data.appName);
    popupModel.setProperty(index, "urgency", data.urgency);
    popupModel.setProperty(index, "expireTimeout", data.expireTimeout);
    popupModel.setProperty(index, "originalImage", data.originalImage);
    replaceCachedImageAt(popupModel, index, data.cachedImage);
    popupModel.setProperty(index, "actionsJson", data.actionsJson);
    popupModel.setProperty(index, "timestamp", oldTimestamp);
    popupModel.setProperty(index, "progress", oldProgress);

    // Update stored notification object. Replacement notifications reuse
    // this popup entry; disconnect the previous update's close handler
    // before swapping the object, or every update piles another closure
    // onto the signal (progress notifications replace many times).
    const notifData = popupState[internalId];
    if (notifData.onClosed && notifData.notification) {
      try {
        notifData.notification.closed.disconnect(notifData.onClosed);
      } catch (e) {}
    }
    notifData.notification = notification;

    // Deep copy actions to preserve them even if QML object clears list
    var safeActions = [];
    if (notification.actions) {
      for (var i = 0; i < notification.actions.length; i++) {
        safeActions.push({
                           "identifier": notification.actions[i].identifier,
                           "actionObject": notification.actions[i]
                         });
      }
    }
    notifData.cachedActions = safeActions;
    notifData.metadata.originalId = data.originalId;

    notification.tracked = true;

    function onClosed() {
      dismissPopup(internalId);
    }
    notification.closed.connect(onClosed);
    notifData.onClosed = onClosed;

    // Update metadata
    notifData.metadata.urgency = data.urgency;
    notifData.metadata.duration = calculateDuration(data);
  }

  function addPopup(quickshellId, notification, data) {
    // Map IDs
    quickshellIdToInternalId[quickshellId] = data.id;

    // Create watcher
    const watcher = notificationWatcherComponent.createObject(root, {
                                                                "targetNotification": notification,
                                                                "targetDataId": data.id
                                                              });

    // Deep copy actions
    var safeActions = [];
    if (notification.actions) {
      for (var i = 0; i < notification.actions.length; i++) {
        safeActions.push({
                           "identifier": notification.actions[i].identifier,
                           "actionObject": notification.actions[i]
                         });
      }
    }

    // Store notification data
    popupState[data.id] = {
      "notification": notification,
      "watcher": watcher,
      "cachedActions": safeActions // Cache actions
                       ,
      "metadata": {
        "originalId": data.originalId // Store original ID
                      ,
        "timestamp": data.timestamp.getTime(),
        "duration": calculateDuration(data),
        "urgency": data.urgency,
        "paused": false,
        "pauseTime": 0
      }
    };

    notification.tracked = true;

    function onClosed() {
      dismissPopup(data.id);
    }
    notification.closed.connect(onClosed);
    popupState[data.id].onClosed = onClosed;

    // Defer list insertion to prevent re-entrant QML incubation crash.
    // Direct insert triggers Repeater.modelUpdated synchronously, which
    // incubates delegates whose signal handlers can re-enter the V4 engine
    // and crash in QV4::Object::insertMember.
    Qt.callLater(() => {
      // Parallel immutable role: delegates can't declare `id` as
      // a required property (reserved), so notifId mirrors it and
      // stays correct under index shifts (insert-at-top model).
      data.notifId = data.id;
      popupModel.insert(0, data);

      // Remove overflow
      while (popupModel.count > maxPopups) {
        const last = popupModel.get(popupModel.count - 1);
        const lastCachedImage = last.cachedImage || "";
        // Remove the model row BEFORE dismiss(): notification.dismiss()
        // synchronously re-enters onClosed → dismissPopup, which would
        // otherwise remove this row and let the remove() below eat the
        // freshly inserted notification instead.
        // Overflow only removes from ACTIVE view, but keeps it for history
        popupModel.remove(popupModel.count - 1);
        popupState[last.id]?.notification?.dismiss(); // Visually dismiss
        // The history row still holds the cached image when there is one;
        // releaseCachedImage keeps the file until it does not.
        releaseCachedImage(lastCachedImage);
        // DO NOT call cleanupNotification here, we want to keep it for history actions
      }
    });
  }

  function findDuplicateNotification(data) {
    const contentId = getContentId(data.summary, data.body, data.appName);

    for (var i = 0; i < popupModel.count; i++) {
      const existing = popupModel.get(i);
      const existingContentId = getContentId(existing.summary, existing.body, existing.appName);
      if (existingContentId === contentId) {
        return existing.id;
      }
    }
    return null;
  }

  function calculateDuration(data) {
    const durations = [Settings.data.notifications?.lowUrgencyDuration * 1000 || 3000, Settings.data.notifications?.normalUrgencyDuration * 1000 || 8000, Settings.data.notifications?.criticalUrgencyDuration * 1000 || 15000];

    if (Settings.data.notifications?.respectExpireTimeout) {
      if (data.expireTimeout === 0)
        return -1; // Never expire
      if (data.expireTimeout > 0)
        return data.expireTimeout;
    }

    return durations[data.urgency];
  }

  function createData(n) {
    const time = new Date();
    const id = Checksum.sha256(JSON.stringify({
                                                "summary": n.summary,
                                                "body": n.body,
                                                "app": n.appName,
                                                "time": time.getTime()
                                              }));

    const image = n.image || getIcon(n.appIcon);
    const imageId = generateImageId(n, image);
    queueImage(image, n.appName || "", n.summary || "", id);

    return {
      "id": id,
      "summary": processNotificationText(n.summary || ""),
      "summaryMarkdown": processNotificationMarkdown(n.summary || ""),
      "body": processNotificationText(n.body || ""),
      "bodyMarkdown": processNotificationMarkdown(n.body || ""),
      "appName": getAppName(n.appName || n.desktopEntry || ""),
      "urgency": n.urgency < 0 || n.urgency > 2 ? 1 : n.urgency,
      "expireTimeout": n.expireTimeout,
      "timestamp": time,
      "progress": 1.0,
      "originalImage": image,
      "cachedImage": image  // Start with original, update when cached
                     ,
      "originalId": n.originalId || n.id || 0 // Ensure originalId is passed through
                    ,
      "actionsJson": JSON.stringify((n.actions || []).map(a => ({
        "text": (a.text || "").trim() || "Action",
        "identifier": a.identifier || ""
      })))
  };
  }

    function findPopupIndex(internalId) {
    for (var i = 0; i < popupModel.count; i++) {
    if (popupModel.get(i).id === internalId) {
    return i;
  }
  }
    return -1;
  }

    function updateNotificationFromObject(internalId) {
    const notifData = popupState[internalId];
    if (!notifData)
    return;
    const index = findPopupIndex(internalId);
    if (index < 0)
    return;
    const data = createData(notifData.notification);
    const existing = popupModel.get(index);

    // Update properties (keeping timestamp and progress)
    popupModel.setProperty(index, "summary", data.summary);
    popupModel.setProperty(index, "summaryMarkdown", data.summaryMarkdown);
    popupModel.setProperty(index, "body", data.body);
    popupModel.setProperty(index, "bodyMarkdown", data.bodyMarkdown);
    popupModel.setProperty(index, "appName", data.appName);
    popupModel.setProperty(index, "urgency", data.urgency);
    popupModel.setProperty(index, "expireTimeout", data.expireTimeout);
    popupModel.setProperty(index, "originalImage", data.originalImage);
    replaceCachedImageAt(popupModel, index, data.cachedImage);
    popupModel.setProperty(index, "actionsJson", data.actionsJson);

    // Update metadata
    notifData.metadata.urgency = data.urgency;
    notifData.metadata.duration = calculateDuration(data);
  }

    function removePopup(id) {
    const index = findPopupIndex(id);
    if (index >= 0) {
    const cachedImage = popupModel.get(index).cachedImage || "";
    popupModel.remove(index);
    releaseCachedImage(cachedImage);
  }
    cleanupNotification(id);
  }

    function cleanupNotification(id) {
    const notifData = popupState[id];
    if (notifData) {
    notifData.watcher?.destroy();
    delete popupState[id];
  }

    // Clean up quickshell ID mapping
    for (const qsId in quickshellIdToInternalId) {
    if (quickshellIdToInternalId[qsId] === id) {
    delete quickshellIdToInternalId[qsId];
    break;
  }
  }
  }

    // Progress updates
    Timer {
    interval: 50
    repeat: true
    running: popupModel.count > 0
    onTriggered: updateAllProgress()
  }

    function updateAllProgress() {
    const now = Date.now();
    const toRemove = [];

    for (var i = 0; i < popupModel.count; i++) {
    const notif = popupModel.get(i);
    const notifData = popupState[notif.id];
    if (!notifData)
    continue;
    const meta = notifData.metadata;
    if (meta.duration === -1 || meta.paused)
    continue;
    const elapsed = now - meta.timestamp;
    const progress = Math.max(1.0 - (elapsed / meta.duration), 0.0);

    if (progress <= 0) {
    toRemove.push(notif.id);
  } else if (Math.abs(notif.progress - progress) > 0.005) {
    popupModel.setProperty(i, "progress", progress);
  }
  }

    if (toRemove.length > 0) {
    animateAndRemove(toRemove[0]);
  }
  }

    // Image handling
    function queueImage(path, appName, summary, notificationId) {
    if (!path || !notificationId)
    return;

    // Cache image:// URIs and temporary file paths (e.g. /tmp/ from Chromium)
    const filePath = path.startsWith("file://") ? path.substring(7) : path;
    const isImageUri = path.startsWith("image://");
    const isTempFile = (path.startsWith("/") || path.startsWith("file://")) && filePath.startsWith("/tmp/");

    if (!isImageUri && !isTempFile)
    return;

    ImagingUi.getNotificationIcon(path, appName, summary, function (cachedPath, success) {
    if (success && cachedPath) {
    updateImagePath(notificationId, "file://" + cachedPath);
  }
  });
  }

    function updateImagePath(notificationId, path) {
      replaceCachedImage(popupModel, notificationId, path);
      replaceHistoryCachedImage(notificationId, path);
    }

    function replaceCachedImage(model, notificationId, path) {
      for (var i = 0; i < model.count; i++) {
        if (model.get(i).id === notificationId) {
          replaceCachedImageAt(model, i, path);
          return;
        }
      }
    }

    function replaceHistoryCachedImage(notificationId, path) {
      for (var i = 0; i < historyModel.count; i++) {
        if (historyModel.get(i).id === notificationId) {
          NosdCore.call("notifications.replace_cached_image", {
            "id": notificationId,
            "cachedImage": path
          });
          return;
        }
      }
      root.pendingHistoryImages[notificationId] = path;
    }

    function flushPendingHistoryImages() {
      for (const id in root.pendingHistoryImages) {
        for (var i = 0; i < historyModel.count; i++) {
          if (historyModel.get(i).id === id) {
            const path = root.pendingHistoryImages[id];
            delete root.pendingHistoryImages[id];
            NosdCore.call("notifications.replace_cached_image", {
              "id": id,
              "cachedImage": path
            });
            break;
          }
        }
      }
    }

    // Assign a row's cachedImage and hand the previous file back to the cache.
    // The old path is released only after the row stopped pointing at it; a
    // row whose image is replaced (a replacement notification, a late cache
    // write) would otherwise leak the PNG it used to render.
    function replaceCachedImageAt(model, index, path) {
      const previous = model.get(index).cachedImage || "";
      if (previous === path)
        return;
      model.setProperty(index, "cachedImage", path);
      releaseCachedImage(previous);
    }

    function updateModel(model, notificationId, prop, value) {
      for (var i = 0; i < model.count; i++) {
        if (model.get(i).id === notificationId) {
          model.setProperty(i, prop, value);
          break;
        }
      }
    }

    // Hand a cached notification image back to the cache, which owns the unlink.
    //
    // The cache key is derived from the source URI (or app+summary for
    // image:// notifications), so two notifications showing the same picture
    // resolve to ONE file in notificationsDir. Deleting it as soon as the row
    // that happened to introduce it leaves the history blanked the image of
    // every other row still referencing it: the delegate then loaded a missing
    // file and Qt logged "QML QQuickImage: Cannot open" again on each of its
    // rebuilds. ImagingUi.releaseNotificationImage keeps the file while
    // another history row, a live popup or an in-flight cache request needs it
    // and is the only code that unlinks one.
    function releaseCachedImage(cachedImage) {
      const path = cachedImageToPath(cachedImage);
      if (!path || !isCachedNotificationImage(cachedImage))
        return;
      if (isCachedImageInUse(path))
        return;
      ImagingUi.releaseNotificationImage(path);
    }

    function cachedImageToPath(cachedImage) {
      return ImagingUi.notificationPath(cachedImage);
    }

    // True while a history row or a live popup still renders this cached PNG.
    // Only the rows answer here: ImagingUi adds its own in-flight
    // requests and decides the unlink (releaseNotificationImage).
    function isCachedImageInUse(cachedPath) {
      cachedPath = cachedImageToPath(cachedPath);
      if (!cachedPath)
        return false;
      for (var i = 0; i < historyModel.count; i++) {
        const row = historyModel.get(i);
        if (cachedImageToPath(row.cachedImage) === cachedPath)
          return true;
      }
      for (var j = 0; j < popupModel.count; j++) {
        const row = popupModel.get(j);
        if (cachedImageToPath(row.cachedImage) === cachedPath)
          return true;
      }
      return false;
    }

    // History management
    function trySaveToHistory(data, notification) {
      if (notification.transient)
        return;
      const s = Settings.data.notifications?.saveToHistory;
      if (s) {
        let ok = true;
        if (data.urgency === 0)
          ok = s.low !== false;
        else if (data.urgency === 1)
          ok = s.normal !== false;
        else if (data.urgency === 2)
          ok = s.critical !== false;
        if (ok)
          addToHistory(data);
      } else {
        addToHistory(data);
      }
    }

    function addToHistory(data) {
      Qt.callLater(() => {
        if (!NosdCore.connected)
          return;
        const pendingImage = root.pendingHistoryImages[data.id];
        if (pendingImage)
          delete root.pendingHistoryImages[data.id];
        NosdCore.call("notifications.record", {
          "notification": {
            "id": data.id,
            "summary": data.summary,
            "summaryMarkdown": data.summaryMarkdown,
            "body": data.body,
            "bodyMarkdown": data.bodyMarkdown,
            "appName": data.appName,
            "urgency": data.urgency,
            "timestamp": data.timestamp instanceof Date ? data.timestamp.getTime() : data.timestamp,
            "originalImage": data.originalImage,
            "cachedImage": pendingImage || data.cachedImage,
            "actionsJson": data.actionsJson,
            "originalId": data.originalId
          }
        });
      });
    }

    function isCachedNotificationImage(cachedImage) {
      const path = cachedImageToPath(cachedImage);
      return path.startsWith(cachedImageToPath(ImagingUi.notificationsDir));
    }

    function loadState() {
    try {
    const notifState = ShellState.getNotificationsState();
    root.lastSeenTs = notifState.lastSeenTs || 0;

    // Migration is now handled in Settings.qml
    Logger.d("Notifications", "Loaded state from ShellState");
  } catch (e) {
    Logger.e("Notifications", "Load state failed:", e);
  }
  }

    function saveState() {
    try {
    ShellState.setNotificationsState({
    lastSeenTs: root.lastSeenTs
  });
    Logger.d("Notifications", "Saved state to ShellState");
  } catch (e) {
    Logger.e("Notifications", "Save state failed:", e);
  }
  }

    function updateLastSeenTs() {
    root.lastSeenTs = Time.timestamp * 1000;
    saveState();
  }

    // Utility functions
    function getAppName(name) {
    if (!name || name.trim() === "")
    return "Unknown";
    name = name.trim();

    if (name.includes(".") && (name.startsWith("com.") || name.startsWith("org.") || name.startsWith("io.") || name.startsWith("net."))) {
    const parts = name.split(".");
    let appPart = parts[parts.length - 1];

    if (!appPart || appPart === "app" || appPart === "desktop") {
    appPart = parts[parts.length - 2] || parts[0];
  }

    if (appPart)
    name = appPart;
  }

    if (name.includes(".")) {
    const parts = name.split(".");
    let displayName = parts[parts.length - 1];

    if (!displayName || /^\d+$/.test(displayName)) {
    displayName = parts[parts.length - 2] || parts[0];
  }

    if (displayName) {
    displayName = displayName.charAt(0).toUpperCase() + displayName.slice(1);
    displayName = displayName.replace(/([a-z])([A-Z])/g, '$1 $2');
    displayName = displayName.replace(/app$/i, '').trim();
    displayName = displayName.replace(/desktop$/i, '').trim();
    displayName = displayName.replace(/flatpak$/i, '').trim();

    if (!displayName) {
    displayName = parts[parts.length - 1].charAt(0).toUpperCase() + parts[parts.length - 1].slice(1);
  }
  }

    return displayName || name;
  }

    let displayName = name.charAt(0).toUpperCase() + name.slice(1);
    displayName = displayName.replace(/([a-z])([A-Z])/g, '$1 $2');
    displayName = displayName.replace(/app$/i, '').trim();
    displayName = displayName.replace(/desktop$/i, '').trim();

    return displayName || name;
  }

    function getIcon(icon) {
    if (!icon)
    return "";
    if (icon.startsWith("/") || icon.startsWith("file://"))
    return icon;
    if (!ThemeIcons.iconExists(icon))
    return "";
    return ThemeIcons.iconFromName(icon);
  }

    function escapeHtml(text) {
    if (!text)
    return "";
    return text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
  }

    function sanitizeMarkdownUrl(url) {
    if (!url)
    return "";
    const trimmed = url.trim();
    if (trimmed === "")
    return "";
    const lower = trimmed.toLowerCase();
    if (lower.startsWith("http://") || lower.startsWith("https://") || lower.startsWith("mailto:")) {
    return encodeURI(trimmed);
  }
    return "";
  }

    function sanitizeMarkdown(text) {
    if (!text)
    return "";

    let input = String(text);

    // Strip images entirely
    input = input.replace(/!\[([^\]]*)\]\(([^)]+)\)/g, function (match, alt) {
    return alt ? alt : "";
  });

    // Extract links into placeholders
    const links = [];
    input = input.replace(/\[([^\]]+)\]\(([^)]+)\)/g, function (match, label, urlAndTitle) {
    const urlPart = (urlAndTitle || "").trim().split(/\s+/)[0] || "";
    const safeUrl = sanitizeMarkdownUrl(urlPart);
    const safeLabel = escapeHtml(label);
    if (!safeUrl)
    return safeLabel;
    const token = "__MDLINK_" + links.length + "__";
    links.push({
    "label": safeLabel,
    "url": safeUrl
  });
    return token;
  });

    // Escape any remaining HTML
    input = escapeHtml(input);

    // Restore sanitized links
    for (let i = 0; i < links.length; i++) {
    const token = "__MDLINK_" + i + "__";
    const link = links[i];
    input = input.split(token).join("[" + link.label + "](" + link.url + ")");
  }

    return input;
  }

    function processNotificationText(text) {
    if (!text)
    return "";

    // Split by tags to process segments separately
    const parts = text.split(/(<[^>]+>)/);
    let result = "";
    const allowedTags = ["b", "i", "u", "a", "br"];

    for (let i = 0; i < parts.length; i++) {
    const part = parts[i];
    if (part.startsWith("<") && part.endsWith(">")) {
    const content = part.substring(1, part.length - 1);
    const firstWord = content.split(/[\s/]/).filter(s => s.length > 0)[0]?.toLowerCase();

    if (allowedTags.includes(firstWord)) {
    // Preserve valid HTML tag
    result += part;
  } else {
    // Unknown tag: drop tag without leaking attributes
    result += "";
  }
  } else {
    // Normal text: escape everything
    result += escapeHtml(part);
  }
  }
    return result;
  }

    function processNotificationMarkdown(text) {
    return sanitizeMarkdown(text);
  }

    function generateImageId(notification, image) {
    if (image && image.startsWith("image://")) {
    if (image.startsWith("image://qsimage/")) {
    const key = (notification.appName || "") + "|" + (notification.summary || "");
    return Checksum.sha256(key);
  }
    return Checksum.sha256(image);
  }
    return "";
  }

    function pauseTimeout(id) {
    const notifData = popupState[id];
    if (notifData && !notifData.metadata.paused) {
    notifData.metadata.paused = true;
    notifData.metadata.pauseTime = Date.now();
  }
  }

    function resumeTimeout(id) {
    const notifData = popupState[id];
    if (notifData && notifData.metadata.paused) {
    notifData.metadata.timestamp += Date.now() - notifData.metadata.pauseTime;
    notifData.metadata.paused = false;
  }
  }

    // Dismiss a popup notification (e.g. clicked close, swipe, or overflow).
    // Removes from popup list but KEEPS data for history.
    function dismissPopup(id) {
    const index = findPopupIndex(id);
    if (index >= 0) {
    const cachedImage = popupModel.get(index).cachedImage || "";
    popupModel.remove(index);
    // A history row normally still references the image; after a history
    // clear this popup is the last consumer and has to release it.
    releaseCachedImage(cachedImage);
  }
  }

    // Same exit as a timeout: the bubble plays motionBubbleOut and then calls
    // dismissPopup itself (DESIGN §3.6). Removing the row directly made the
    // bubble vanish without an exit.
    function dismissOldestPopup() {
    if (popupModel.count > 0) {
    const lastNotif = popupModel.get(popupModel.count - 1);
    animateAndRemove(lastNotif.id);
  }
  }

    function dismissAllPopups() {
    const release = {};
    for (var i = 0; i < popupModel.count; i++) {
    const cachedImage = popupModel.get(i).cachedImage || "";
    if (cachedImage)
    release[cachedImage] = true;
  }
    for (const id in popupState) {
    popupState[id].notification?.dismiss();
    popupState[id].watcher?.destroy();
  }
    popupModel.clear();
    popupState = {};
    quickshellIdToInternalId = {};
    for (const cachedImage in release) {
    releaseCachedImage(cachedImage);
  }
  }

    function invokeActionAndSuppressClose(id, actionId) {
    const notifData = popupState[id];
    const notification = notifData?.notification;
    const onClosed = notifData?.onClosed;
    let restoreClosedHandler = false;

    if (notification && onClosed) {
    try {
    // A successful action may synchronously close the notification. Disconnect
    // our close handler first so the popup is only dismissed by the action path.
    notification.closed.disconnect(onClosed);
    restoreClosedHandler = true;
  } catch (e) {}
  }

    const invoked = invokeAction(id, actionId);

    if (!invoked && restoreClosedHandler && notification && onClosed) {
    try {
    // If invoking the action failed, restore normal close handling for this popup.
    notification.closed.connect(onClosed);
  } catch (e) {}
  }

    return invoked;
  }

    function invokeAction(id, actionId) {
    let invoked = false;
    const notifData = popupState[id];

    if (notifData && notifData.notification) {
    const actionsToUse = (notifData.notification.actions && notifData.notification.actions.length > 0) ? notifData.notification.actions : (notifData.cachedActions || []);

    if (actionsToUse && actionsToUse.length > 0) {
    for (const item of actionsToUse) {
    const itemId = item.identifier;
    const actionObj = item.actionObject ? item.actionObject : item;

    if (itemId === actionId) {
    if (actionObj.invoke) {
    try {
    actionObj.invoke();
    invoked = true;
  } catch (e) {
    Logger.w("NotificationService", "invoke() failed, trying manual fallback: " + e);
    if (manualInvoke(notifData.metadata.originalId, itemId)) {
    invoked = true;
  }
  }
  } else {
    if (manualInvoke(notifData.metadata.originalId, itemId)) {
    invoked = true;
  }
  }
    break;
  }
  }
  }

    if (!invoked && notifData.metadata.originalId) {
    Logger.w("NotificationService", "Action objects exhausted, trying manual invoke for id=" + id + " action=" + actionId);
    invoked = manualInvoke(notifData.metadata.originalId, actionId);
  }
  } else if (!notifData) {
    Logger.w("NotificationService", "No active notification data for id=" + id + ", searching history for manual invoke");
    for (var i = 0; i < historyModel.count; i++) {
    if (historyModel.get(i).id === id) {
    const histEntry = historyModel.get(i);
    if (histEntry.originalId) {
    invoked = manualInvoke(histEntry.originalId, actionId);
  }
    break;
  }
  }
  }

    if (!invoked) {
    Logger.w("NotificationService", "Failed to invoke action '" + actionId + "' for notification " + id);
    return false;
  }

    // Clear actions after use
    updateModel(popupModel, id, "actionsJson", "[]");
    NosdCore.call("notifications.clear_actions", {
      "id": id
    });

    return true;
  }

    function manualInvoke(originalId, actionId) {
    if (!originalId) {
    return false;
  }

    try {
    // Construct the signal emission using dbus-send
    // dbus-send --session --type=signal /org/freedesktop/Notifications org.freedesktop.Notifications.ActionInvoked uint32:ID string:"KEY"
    const args = ["dbus-send", "--session", "--type=signal", "/org/freedesktop/Notifications", "org.freedesktop.Notifications.ActionInvoked", "uint32:" + originalId, "string:" + actionId];

    Quickshell.execDetached(args);
    return true;
  } catch (e) {
    Logger.e("NotificationService", "Manual invoke failed: " + e);
    return false;
  }
  }

    function focusSenderWindow(appName) {
    if (!appName || appName === "" || appName === "Unknown")
    return false;

    const normalizedName = appName.toLowerCase().replace(/\s+/g, "");

    const windowsModel = NosdCore.listModel("compositor.windows");
    for (var i = 0; i < windowsModel.count; i++) {
      const win = windowsModel.get(i);
      const winAppId = (win.appId || "").toLowerCase();

      const segments = winAppId.split(".");
      const lastSegment = segments[segments.length - 1] || "";

      if (winAppId === normalizedName || lastSegment === normalizedName || winAppId.includes(normalizedName) || normalizedName.includes(lastSegment)) {
        NosdCore.call("compositor.focus_window", {
          id: win.id
        });
        return true;
      }
    }

    Logger.d("NotificationService", "No window found for app: " + appName);
    return false;
  }

    function removeFromHistory(notificationId) {
      for (var i = 0; i < historyModel.count; i++) {
        const notif = historyModel.get(i);
        if (notif.id === notificationId) {
          const notifCachedImage = notif.cachedImage || "";
          NosdCore.call("notifications.remove", {
            "id": notificationId,
            "keepImages": true
          }, function () {
            root.releaseCachedImage(notifCachedImage);
          });
          return true;
        }
      }
      return false;
    }

    function removeOldestHistory() {
      if (historyModel.count === 0)
        return false;
      const oldest = historyModel.get(historyModel.count - 1);
      const oldestCachedImage = oldest.cachedImage || "";
      NosdCore.call("notifications.remove", {
        "id": oldest.id,
        "keepImages": true
      }, function () {
        root.releaseCachedImage(oldestCachedImage);
      });
      return true;
    }

    function clearHistory() {
      // 延后释放由 QML 的引用门控决定：daemon 清空行不删文件，
      // 正在显示的弹窗与在途缓存请求仍持有对应 PNG。
      const release = [];
      for (var i = 0; i < historyModel.count; i++) {
        const cachedImage = historyModel.get(i).cachedImage || "";
        if (cachedImage && release.indexOf(cachedImage) < 0)
          release.push(cachedImage);
      }
      NosdCore.call("notifications.clear", {
        "keepImages": true
      }, function () {
        for (const cachedImage of release)
          root.releaseCachedImage(cachedImage);
      });
    }

    function getHistorySnapshot() {
    const items = [];
    for (var i = 0; i < historyModel.count; i++) {
    const entry = historyModel.get(i);
    items.push({
    "id": entry.id,
    "summary": entry.summary,
    "body": entry.body,
    "appName": entry.appName,
    "urgency": entry.urgency,
    "timestamp": entry.timestamp instanceof Date ? entry.timestamp.getTime() : entry.timestamp,
    "originalImage": entry.originalImage,
    "cachedImage": entry.cachedImage
  });
  }
    return items;
  }

    // Signals
    signal animateAndRemove(string notificationId)

    onDoNotDisturbChanged: {
      root._syncDndToDaemon();
      if (_syncingDnd)
        return;
      if (Settings.data.notifications.doNotDisturb !== doNotDisturb)
        Settings.data.notifications.doNotDisturb = doNotDisturb;
      ToastService.showNotice(doNotDisturb ? I18n.tr("toast.do-not-disturb.enabled") : I18n.tr("toast.do-not-disturb.disabled"), doNotDisturb ? I18n.tr("toast.do-not-disturb.enabled-desc") : I18n.tr("toast.do-not-disturb.disabled-desc"), doNotDisturb ? "bell-off" : "bell");
    }

    // Media toast functionality
    property string previousMediaTitle: ""
    property string previousMediaArtist: ""
    property bool previousMediaIsPlaying: false
    property bool mediaToastInitialized: false

    Timer {
    id: mediaToastInitTimer
    interval: 3000 // Wait 3 seconds after startup to avoid initial toast
    running: true
    onTriggered: {
    root.mediaToastInitialized = true;
    root.previousMediaTitle = MediaService.trackTitle;
    root.previousMediaArtist = MediaService.trackArtist;
    root.previousMediaIsPlaying = MediaService.isPlaying;
  }
  }

    Timer {
    id: mediaToastDebounce
    interval: 250 // Dynamic interval based on player
    onTriggered: {
    checkMediaToast();
  }
  }

    function checkMediaToast() {
    if (!Settings.data.notifications.enableMediaToast || !mediaToastInitialized)
    return;

    if (doNotDisturb || PerformanceModeState.performanceMode)
    return;

    // Re-evaluate player identity here to handle race conditions where
    // the identity wasn't updated yet when the timer started.
    const player = (MediaService.playerIdentity || "").toLowerCase();
    const browsers = ["firefox", "chromium", "chrome", "brave", "edge", "opera", "vivaldi", "zen"];
    const isBrowser = browsers.some(b => player.includes(b));

    // Safety check: If it's a browser, ensure we waited long enough.
    // If we started with a short interval (e.g. 250ms because we thought it was Spotify),
    // correct it now and wait the full duration.
    if (isBrowser && mediaToastDebounce.interval < 1500) {
    mediaToastDebounce.interval = 1500;
    mediaToastDebounce.restart();
    return;
  }

    const title = MediaService.trackTitle || "";
    const artist = MediaService.trackArtist || "";
    const isPlaying = MediaService.isPlaying;

    // Only show toast if something meaningful changed
    const titleChanged = title !== previousMediaTitle && title !== "";
    const playStateChanged = isPlaying !== previousMediaIsPlaying;
    const hasMedia = title !== "" || artist !== "";

    // Browser Specific Logic:
    // If a browser reports a new title but is PAUSED, ignore it.
    if (isBrowser && !isPlaying && titleChanged) {
    previousMediaTitle = title;
    previousMediaArtist = artist;
    previousMediaIsPlaying = isPlaying;
    return;
  }

    if (hasMedia && (titleChanged || playStateChanged)) {
    const icon = isPlaying ? "media-play" : "media-pause";
    let message = "";

    if (artist && title) {
    message = artist + " — " + title;
  } else if (title) {
    message = title;
  } else if (artist) {
    message = artist;
  }

    if (message !== "") {
    const toastTitle = isPlaying ? I18n.tr("common.play") : I18n.tr("common.pause");
    ToastService.showNotice(toastTitle, message, icon, 3000);
  }
  }

    previousMediaTitle = title;
    previousMediaArtist = artist;
    previousMediaIsPlaying = isPlaying;
  }

    Connections {
    target: MediaService

    function onTrackTitleChanged() {
    restartDebounce();
  }

    function onTrackArtistChanged() {
    restartDebounce();
  }

    function onIsPlayingChanged() {
    restartDebounce();
  }

    function onPlayerIdentityChanged() {
    restartDebounce();
  }
  }

    function restartDebounce() {
    const player = (MediaService.playerIdentity || "").toLowerCase();
    const browsers = ["firefox", "chromium", "chrome", "brave", "edge", "opera", "vivaldi"];
    const isBrowser = browsers.some(b => player.includes(b));

    // Use long delay for browsers to filter hover previews, short for music apps
    mediaToastDebounce.interval = isBrowser ? 1500 : 250;
    mediaToastDebounce.restart();
  }
  }

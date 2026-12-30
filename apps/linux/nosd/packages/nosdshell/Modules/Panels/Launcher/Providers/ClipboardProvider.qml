import Nosd.Core 1.0
import QtQuick
import Quickshell
import qs.Commons
import qs.Services.Plugins

Item {
  id: root

  // Provider metadata
  property string name: I18n.tr("launcher.providers.clipboard")
  property var launcher: null
  property string iconMode: Settings.data.appLauncher.iconMode
  property string supportedLayouts: "list" // List view for clipboard content
  property bool wrapNavigation: false // Don't wrap at end of list

  // Provider capabilities
  property bool handleSearch: false // Don't handle regular search

  // Preview support
  property bool hasPreview: Settings.data.appLauncher.enableClipPreview
  property string previewComponentPath: "./ClipboardPreview.qml"

  // Daemon clipboard state (clipboard.state / clipboard.items topics)
  readonly property var stateTopic: NosdCore.topic("clipboard.state")
  readonly property var itemsTopic: NosdCore.topic("clipboard.items")
  readonly property var clipboardState: stateTopic.data
  readonly property bool clipboardAvailable: stateTopic.ready && clipboardState.available === true
  readonly property bool active: Settings.data.appLauncher.enableClipboardHistory && clipboardAvailable
  readonly property bool loading: !NosdCore.connected || !stateTopic.ready || !itemsTopic.ready
  readonly property int stateRev: stateTopic.rev
  readonly property int itemsRev: itemsTopic.rev

  NosdSubscription {
    topics: ["clipboard.state", "clipboard.items"]
    active: true
  }

  onStateRevChanged: root._refreshLauncher()
  onItemsRevChanged: root._refreshLauncher()

  // Categories
  property var availableCategories: Settings.data.appLauncher.enableClipboardChips ? ["All", "Images", "Links", "Files", "Code", "Colors"] : []
  property string selectedCategory: "All"

  function selectCategory(cat) {
    if (selectedCategory !== cat) {
      selectedCategory = cat;
      if (launcher) {
        launcher.updateResults();
      }
    }
  }

  property var categoryIcons: {
    "All": iconMode === "tabler" ? "border-all" : "view-grid",
    "Images": iconMode === "tabler" ? "photo" : "image",
    "Links": iconMode === "tabler" ? "link" : "insert-link",
    "Files": iconMode === "tabler" ? "file" : "text-x-generic",
    "Code": iconMode === "tabler" ? "code" : "text-x-script",
    "Colors": iconMode === "tabler" ? "palette" : "color-picker"
  }

  function _refreshLauncher() {
    if (launcher && launcher.searchText.startsWith(">clip")) {
      launcher.updateResults();
    }
  }

  function _rows() {
    const model = NosdCore.listModel("clipboard.items");
    const rows = [];
    for (let i = 0; i < model.count; ++i) {
      const row = model.get(i);
      if (row) {
        rows.push(row);
      }
    }
    return rows;
  }

  function _formatBytes(bytes) {
    const value = Number(bytes || 0);
    if (value <= 0) {
      return "";
    }
    if (value < 1024) {
      return value + " B";
    }
    if (value < 1024 * 1024) {
      return (value / 1024).toFixed(1) + " KiB";
    }
    return (value / (1024 * 1024)).toFixed(1) + " MiB";
  }

  function _formatRelative(timestampMs) {
    const ms = Number(timestampMs || 0);
    if (ms <= 0) {
      return "";
    }
    return Time.formatRelativeTime(new Date(ms));
  }

  function _loadingEntry() {
    return {
      "name": I18n.tr("launcher.providers.clipboard-loading"),
      "description": I18n.tr("launcher.providers.emoji-loading-description"),
      "icon": iconMode === "tabler" ? "refresh" : "view-refresh",
      "isTablerIcon": true,
      "isImage": false,
      "onActivate": function () {}
    };
  }

  function _disabledEntry() {
    return {
      "name": I18n.tr("launcher.providers.clipboard-history-disabled"),
      "description": I18n.tr("launcher.providers.clipboard-history-disabled-description"),
      "icon": iconMode === "tabler" ? "refresh" : "view-refresh",
      "isTablerIcon": true,
      "isImage": false,
      "onActivate": function () {}
    };
  }

  // Initialize provider
  function init() {
    Logger.d("ClipboardProvider", "Initialized");
  }

  // Check if this provider handles the command
  function handleCommand(searchText) {
    return searchText.startsWith(">clip");
  }

  // Return available commands when user types ">"
  function commands() {
    return [
          {
            "name": ">clip",
            "description": I18n.tr("launcher.providers.clipboard-search-description"),
            "icon": iconMode === "tabler" ? "clipboard" : "diodon",
            "isTablerIcon": true,
            "isImage": false,
            "onActivate": function () {
              launcher.setSearchText(">clip ");
            }
          },
          {
            "name": ">clip clear",
            "description": I18n.tr("launcher.providers.clipboard-clear-description"),
            "icon": iconMode === "tabler" ? "trash" : "user-trash",
            "isTablerIcon": true,
            "isImage": false,
            "onActivate": function () {
              root.wipeAll();
              launcher.close();
            }
          }
        ];
  }

  // Get search results
  function getResults(searchText) {
    if (!searchText.startsWith(">clip")) {
      return [];
    }

    const query = searchText.slice(5).trim();

    if (root.loading) {
      return [root._loadingEntry()];
    }

    if (!root.active) {
      return [root._disabledEntry()];
    }

    // Special command: clear
    if (query === "clear") {
      return [
            {
              "name": I18n.tr("launcher.providers.clipboard-clear-history"),
              "description": I18n.tr("launcher.providers.clipboard-clear-description-full"),
              "icon": iconMode === "tabler" ? "trash" : "user-trash",
              "isTablerIcon": true,
              "isImage": false,
              "onActivate": function () {
                root.wipeAll();
                launcher.close();
              }
            }
          ];
    }

    const items = root._rows();
    const searchTerm = query.toLowerCase();
    const catMap = {
      "Images": "image",
      "Links": "link",
      "Files": "file",
      "Code": "code",
      "Colors": "color"
    };

    const results = [];

    items.forEach(function (item) {
      const kind = item.kind || "text";
      // Category filter
      if (Settings.data.appLauncher.enableClipboardChips && root.selectedCategory !== "All") {
        if (kind !== catMap[root.selectedCategory]) {
          return;
        }
      }

      const preview = (item.preview || "").toLowerCase();
      if (searchTerm && preview.indexOf(searchTerm) === -1) {
        return;
      }

      const entry = kind === "image" ? root.formatImageEntry(item) : root.formatTextEntry(item);
      entry.contentType = kind;
      entry.kind = kind;
      entry.onActivate = function () {
        if (Settings.data.appLauncher.autoPasteClipboard) {
          launcher.closeImmediately();
          Qt.callLater(() => {
                         root.pasteFromClipboard(entry);
                       });
        } else {
          root.copyToClipboard(entry);
          launcher.close();
        }
      };

      results.push(entry);
    });

    // Show empty state if no results
    if (results.length === 0) {
      results.push({
                     "name": searchTerm ? "No matching clipboard items" : "Clipboard is empty",
                     "description": searchTerm ? `No items containing "${query}"` : "Copy something to see it here",
                     "icon": iconMode === "tabler" ? "clipboard" : "text-x-generic",
                     "isTablerIcon": true,
                     "isImage": false,
                     "onActivate": function () {// Do nothing
                     }
                   });
    }

    return results;
  }

  function formatImageEntry(item) {
    const width = Number(item.imageWidth || 0);
    const height = Number(item.imageHeight || 0);
    const bytes = Number(item.byteLen || 0);
    const mime = item.mime || "image/png";
    const fmt = (mime.split("/")[1] || "image").toUpperCase();
    const timeStr = root._formatRelative(item.timestamp);
    let desc = fmt;
    if (width > 0 && height > 0) {
      desc += ` • ${width}×${height}`;
    }
    const size = root._formatBytes(bytes);
    if (size) {
      desc += ` • ${size}`;
    }
    if (timeStr) {
      desc += ` • ${timeStr}`;
    }

    return {
      "name": width > 0 && height > 0 ? `Image ${width}×${height}` : "Image",
      "description": desc,
      "icon": iconMode === "tabler" ? "photo" : "image",
      "isTablerIcon": true,
      "isImage": true,
      "imageWidth": width,
      "imageHeight": height,
      "clipboardId": item.id,
      "mime": mime,
      "preview": item.preview || "",
      "text": item.text || "",
      "imagePath": item.imagePath || "",
      "thumbnailPath": item.thumbnailPath || "",
      "byteLen": bytes,
      "timestamp": Number(item.timestamp || 0),
      "pinned": item.pinned === true,
      "provider": root
    };
  }

  function formatTextEntry(item) {
    const kind = item.kind || "text";
    const preview = (item.preview || "").trim();
    const lines = preview.split('\n').filter(l => l.trim());

    let title = lines[0] || "Empty text";
    if (title.length > 60) {
      title = title.substring(0, 57) + "...";
    }

    let description = "";
    if (lines.length > 1) {
      description = lines[1];
      if (description.length > 80) {
        description = description.substring(0, 77) + "...";
      }
    } else {
      // Preview is truncated at ~160 chars, so we can't show exact count
      if (preview.length >= 160) {
        description = I18n.tr("toast.clipboard.long-text");
      } else {
        const chars = preview.length;
        const words = preview.split(/\s+/).length;
        description = `${chars} characters, ${words} word${words !== 1 ? 's' : ''}`;
      }
    }

    const timeStr = root._formatRelative(item.timestamp);
    if (timeStr) {
      description += ` • ${timeStr}`;
    }

    let defaultIcon = iconMode === "tabler" ? "clipboard" : "text-x-generic";
    let colorHex = "";
    if (Settings.data.appLauncher.enableClipboardSmartIcons) {
      if (kind === "link") {
        defaultIcon = iconMode === "tabler" ? "link" : "insert-link";
      } else if (kind === "file") {
        defaultIcon = iconMode === "tabler" ? "file" : "text-x-generic";
      } else if (kind === "code") {
        defaultIcon = iconMode === "tabler" ? "code" : "text-x-script";
      } else if (kind === "color") {
        defaultIcon = iconMode === "tabler" ? "palette" : "color-picker";
        colorHex = item.color || preview;
      }
    }

    return {
      "name": title,
      "description": description,
      "icon": defaultIcon,
      "isTablerIcon": true,
      "isImage": false,
      "clipboardId": item.id,
      "mime": item.mime || "text/plain",
      "preview": preview,
      "text": item.text || preview,
      "contentType": kind,
      "colorHex": colorHex,
      "timestamp": Number(item.timestamp || 0),
      "pinned": item.pinned === true,
      "provider": root
    };
  }

  function _fileUrl(path) {
    if (!path) {
      return "";
    }
    return "file://" + path;
  }

  function getImageForItem(clipboardId) {
    const model = NosdCore.listModel("clipboard.items");
    const index = model.indexOfKey(String(clipboardId));
    if (index < 0) {
      return "";
    }
    const row = model.get(index);
    if (!row) {
      return "";
    }
    return root._fileUrl(row.thumbnailPath || row.imagePath || "");
  }

  // Image URL for an entry (thumbnail when available)
  function getImageUrl(item) {
    if (!item) {
      return "";
    }
    return root._fileUrl(item.thumbnailPath || item.imagePath || "");
  }

  // -------------------------
  // Item actions for launcher delegate
  function getItemActions(item) {
    if (!item || item.clipboardId === undefined || item.clipboardId === null)
      return [];

    var actions = [];

    // Annotation tool for images (stdin fed from the daemon image cache)
    if (item.isImage && Settings.data.appLauncher.screenshotAnnotationTool.trim() !== "") {
      actions.push({
                     "icon": "pencil",
                     "tooltip": I18n.tr("tooltips.open-annotation-tool"),
                     "action": function () {
                       const tool = Settings.data.appLauncher.screenshotAnnotationTool.trim();
                       const path = item.imagePath || "";
                       if (path !== "") {
                         const quoted = "'" + path.replace(/'/g, "'\\''") + "'";
                         Quickshell.execDetached(["sh", "-c", tool + " < " + quoted]);
                       }
                       if (launcher)
                         launcher.close();
                     }
                   });
    }

    // Pin / unpin action
    actions.push({
                   "icon": item.pinned ? "unpin" : "pin",
                   "tooltip": I18n.tr(item.pinned ? "common.unpin" : "common.pin"),
                   "action": function () {
                     NosdCore.call("clipboard.pin", {
                       "id": Number(item.clipboardId),
                       "pinned": !item.pinned
                     });
                   }
                 });

    // Delete action
    actions.push({
                   "icon": "trash",
                   "tooltip": I18n.tr("launcher.providers.clipboard-delete"),
                   "action": function () {
                     root.deleteItem(item);
                   }
                 });

    return actions;
  }

  function canDeleteItem(item) {
    return item && item.clipboardId !== undefined && item.clipboardId !== null;
  }

  function deleteItem(item) {
    if (!root.canDeleteItem(item))
      return;
    NosdCore.call("clipboard.delete", {
      "id": Number(item.clipboardId)
    });
  }

  function copyToClipboard(item) {
    if (!item || item.clipboardId === undefined || item.clipboardId === null)
      return;
    NosdCore.call("clipboard.copy_item", {
      "id": Number(item.clipboardId)
    }, function (ok, _result, error) {
      if (!ok) {
        Logger.w("ClipboardProvider", "clipboard.copy_item failed: " + (error || "unknown"));
      }
    });
  }

  function pasteFromClipboard(item) {
    if (!item || item.clipboardId === undefined || item.clipboardId === null)
      return;
    const pasteKeys = item.isImage ? ["wtype", "-M", "ctrl", "-k", "v"] : ["wtype", "-M", "ctrl", "-M", "shift", "v"];
    NosdCore.call("clipboard.copy_item", {
      "id": Number(item.clipboardId)
    }, function (ok, _result, error) {
      if (!ok) {
        Logger.w("ClipboardProvider", "clipboard.copy_item failed: " + (error || "unknown"));
        return;
      }
      Quickshell.execDetached(pasteKeys);
    });
  }

  function wipeAll() {
    NosdCore.call("clipboard.wipe", {});
  }

  // Get preview data for the preview panel
  function getPreviewData(item) {
    if (!item)
      return null;
    return {
      "clipboardId": item.clipboardId,
      "isImage": item.isImage,
      "mime": item.mime,
      "preview": item.preview,
      "text": item.text || "",
      "imagePath": item.imagePath || "",
      "thumbnailPath": item.thumbnailPath || "",
      "imageWidth": item.imageWidth || 0,
      "imageHeight": item.imageHeight || 0,
      "byteLen": item.byteLen || 0,
      "kind": item.contentType || "text",
      "timestamp": item.timestamp || 0,
      "pinned": item.pinned === true
    };
  }
}

import Nosd.Core 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.Commons
import qs.Widgets

Item {
  id: previewPanel

  property var currentItem: null
  property string fullContent: ""
  property string imageSource: ""
  property bool loadingFullContent: false
  property bool isImageContent: false
  property string mime: ""
  property int imageWidth: 0
  property int imageHeight: 0
  property int byteLen: 0

  implicitHeight: contentArea.implicitHeight + Style.margin2L

  onCurrentItemChanged: loadContent()

  function _fileUrl(path) {
    if (!path) {
      return "";
    }
    return "file://" + path;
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

  readonly property string imageMetaText: {
    let format = (mime || "image").split("/")[1] || "image";
    format = format.toUpperCase();
    const parts = [format];
    if (imageWidth > 0 && imageHeight > 0) {
      parts.push(`${imageWidth}×${imageHeight}`);
    }
    const size = _formatBytes(byteLen);
    if (size) {
      parts.push(size);
    }
    return parts.join(" • ");
  }

  function loadContent() {
    fullContent = "";
    imageSource = "";
    loadingFullContent = false;
    isImageContent = false;
    mime = "";
    imageWidth = 0;
    imageHeight = 0;
    byteLen = 0;

    if (!currentItem || currentItem.clipboardId === undefined || currentItem.clipboardId === null) {
      return;
    }

    const requestedId = Number(currentItem.clipboardId);
    isImageContent = currentItem.isImage === true;
    mime = currentItem.mime || "";
    imageWidth = Number(currentItem.imageWidth || 0);
    imageHeight = Number(currentItem.imageHeight || 0);
    byteLen = Number(currentItem.byteLen || 0);

    if (isImageContent) {
      imageSource = _fileUrl(currentItem.imagePath || currentItem.thumbnailPath || "");
      loadingFullContent = imageSource === "";
    } else {
      fullContent = currentItem.text || currentItem.preview || "";
      loadingFullContent = typeof currentItem.text !== "string";
    }

    // Pull the authoritative record (full text and image cache path) from the daemon.
    NosdCore.call("clipboard.get_item", {
      "id": requestedId
    }, function (ok, result) {
      if (!previewPanel || !previewPanel.currentItem) {
        return;
      }
      if (Number(previewPanel.currentItem.clipboardId) !== requestedId) {
        return;
      }
      if (ok && result) {
        previewPanel.mime = result.mime || previewPanel.mime;
        previewPanel.imageWidth = Number(result.imageWidth || 0);
        previewPanel.imageHeight = Number(result.imageHeight || 0);
        previewPanel.byteLen = Number(result.byteLen || 0);
        if (result.kind === "image") {
          previewPanel.isImageContent = true;
          const path = result.imagePath || result.thumbnailPath || "";
          if (path !== "") {
            previewPanel.imageSource = previewPanel._fileUrl(path);
          }
        } else {
          previewPanel.isImageContent = false;
          if (typeof result.text === "string") {
            previewPanel.fullContent = result.text;
          }
        }
      }
      previewPanel.loadingFullContent = false;
    });
  }

  Item {
    id: contentArea
    anchors.fill: parent
    anchors.margins: Style.marginS

    BusyIndicator {
      anchors.centerIn: parent
      running: loadingFullContent
      visible: loadingFullContent
      width: Style.baseWidgetSize
      height: width
    }

    // Preview for image entry
    ColumnLayout {
      anchors.fill: parent
      anchors.margins: Style.marginS
      spacing: Style.marginS
      visible: isImageContent && !loadingFullContent && imageSource !== ""

      NImageRounded {
        id: previewImage
        Layout.fillWidth: true
        Layout.fillHeight: true
        radius: Style.marginS
        imagePath: previewPanel.imageSource
        sourceSize: {
          const dpr = Screen.devicePixelRatio || 1;
          return Qt.size(Math.max(1, Math.ceil(width * dpr)), Math.max(1, Math.ceil(height * dpr)));
        }
        imageFillMode: Image.PreserveAspectFit
      }

      NDivider {
        Layout.fillWidth: true
        Layout.bottomMargin: Style.marginS
      }

      NText {
        Layout.fillWidth: true
        text: previewPanel.imageMetaText
        pointSize: Style.fontSizeS
        color: Colors.onWallpaperSecondary
      }
    }

    // Preview for text entry
    ColumnLayout {
      anchors.fill: parent
      anchors.margins: Style.marginS
      spacing: Style.marginS
      visible: !isImageContent && !loadingFullContent

      NScrollView {
        id: clipboardScrollView
        Layout.fillWidth: true
        Layout.fillHeight: true
        horizontalPolicy: Settings.data.appLauncher.clipboardWrapText ? ScrollBar.AlwaysOff : ScrollBar.AsNeeded

        NText {
          text: previewPanel.fullContent
          width: Settings.data.appLauncher.clipboardWrapText ? clipboardScrollView.availableWidth : implicitWidth
          wrapMode: Settings.data.appLauncher.clipboardWrapText ? Text.Wrap : Text.NoWrap
          textFormat: Text.PlainText
          font.pointSize: Style.fontSizeM
          font.family: Settings.data.ui.fontFixed
          color: Colors.onWallpaper
        }
      }

      NDivider {
        Layout.fillWidth: true
        Layout.bottomMargin: Style.marginS
      }

      NText {
        Layout.fillWidth: true
        visible: fullContent.length > 0
        text: {
          const chars = fullContent.length;
          const words = fullContent.split(/\s+/).filter(w => w.length > 0).length;
          const lines = fullContent.split('\n').length;
          return `${chars} chars, ${words} words, ${lines} lines`;
        }
        pointSize: Style.fontSizeS
        color: Colors.onWallpaperSecondary
      }
    }
  }
}

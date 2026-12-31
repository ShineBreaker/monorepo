import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import qs.Commons
import qs.Services.UI
import qs.Widgets

ColumnLayout {
  id: root

  property string selectedDirectory: ""
  property string selectedWallpaper: ""
  property string previewCachedPath: ""

  signal directoryChanged(string directory)
  signal wallpaperChanged(string wallpaper)

  onSelectedWallpaperChanged: {
    if (!selectedWallpaper) {
      previewCachedPath = "";
      return;
    }
    if (ImagingUi.initialized) {
      ImagingUi.getLarge(selectedWallpaper, Screen.width, Screen.height, function (path, success) {
        if (root)
          root.previewCachedPath = success ? path : selectedWallpaper;
      });
    } else {
      previewCachedPath = selectedWallpaper;
    }
  }

  spacing: Style.marginL

  // Large preview area
  Rectangle {
    Layout.fillWidth: true
    Layout.fillHeight: true
    Layout.minimumHeight: Style.setupWallpaperPreviewHeight
    color: Colors.overlay("idle")
    radius: Style.radiusWindow

    // Image with rounded corners
    NImageRounded {
      anchors.fill: parent
      visible: previewCachedPath !== ""
      imagePath: previewCachedPath
      sourceSize: {
        const dpr = Screen.devicePixelRatio || 1;
        return Qt.size(Math.max(1, Math.ceil(width * dpr)), Math.max(1, Math.ceil(height * dpr)));
      }
      radius: Style.radiusWindow
      borderColor: previewCachedPath !== "" ? Colors.mPrimary : Colors.mOutline
      borderWidth: previewCachedPath !== "" ? 2 : 1
      imageFillMode: Image.PreserveAspectCrop
    }

    ColumnLayout {
      anchors.centerIn: parent
      spacing: Style.marginL
      visible: selectedWallpaper === ""

      Rectangle {
        Layout.alignment: Qt.AlignHCenter
        width: Style.setupEmptyIconSize
        height: Style.setupEmptyIconSize
        radius: width / 2
        color: Colors.mPrimary

        NIcon {
          icon: "sparkles"
          pointSize: Style.fontSizeXXL
          color: Colors.mOnPrimary
          anchors.centerIn: parent
        }
      }

      NText {
        text: I18n.tr("setup.wallpaper.select-prompt")
        pointSize: Style.fontSizeL
        color: Colors.mOnSurfaceVariant
        Layout.alignment: Qt.AlignHCenter
        font.weight: Style.fontWeightMedium
      }
    }
  }

  // Wallpaper gallery strip
  Item {
    Layout.fillWidth: true
    Layout.preferredHeight: Style.setupWallpaperStripHeight
    visible: filteredWallpapers.length > 0

    GridView {
      id: galleryGrid
      readonly property int thumbWidth: 120
      readonly property int thumbHeight: 80

      anchors.fill: parent
      clip: true
      flow: GridView.FlowTopToBottom
      cellWidth: thumbWidth + Style.marginM
      cellHeight: height
      cacheBuffer: Math.round(640 * Style.uiScaleRatio)
      boundsBehavior: Flickable.StopAtBounds
      model: filteredWallpapers

      ScrollBar.horizontal: ScrollBar {
        id: galleryScrollBar
        parent: galleryGrid
        x: 0
        y: galleryGrid.height - height
        width: galleryGrid.width
        policy: ScrollBar.AsNeeded
        interactive: galleryGrid.contentWidth > galleryGrid.width

        contentItem: Rectangle {
          implicitWidth: Style.scrollbarHandleMinSize
          implicitHeight: Style.scrollbarHandleWidth
          radius: Style.radiusMicro
          color: galleryScrollBar.pressed ? Colors.overlay("press") : galleryScrollBar.hovered ? Colors.overlay("checked") : Colors.overlay("indicator")
          opacity: galleryScrollBar.policy === ScrollBar.AlwaysOn ? 1.0 : galleryGrid.contentWidth > galleryGrid.width ? ((Settings.data.ui.scrollbarAlwaysVisible || galleryScrollBar.active || galleryScrollBar.hovered) ? 1.0 : 0.0) : 0.0

          Behavior on opacity {
            NAnim {
              duration: Style.motionPointer
              curve: "swift"
            }
          }
        }

        background: Rectangle {
          implicitHeight: Style.scrollbarHandleWidth
          color: "transparent"
          opacity: galleryScrollBar.policy === ScrollBar.AlwaysOn ? 0.3 : galleryGrid.contentWidth > galleryGrid.width ? ((Settings.data.ui.scrollbarAlwaysVisible || galleryScrollBar.active || galleryScrollBar.hovered) ? 0.3 : 0.0) : 0.0
          radius: Style.radiusMicro / 2

          Behavior on opacity {
            NAnim {
              duration: Style.motionPointer
              curve: "swift"
            }
          }
        }
      }

      delegate: Item {
        id: thumbDelegate
        required property string modelData
        readonly property int baseWidth: galleryGrid.thumbWidth
        readonly property int baseHeight: galleryGrid.thumbHeight
        readonly property int thumbRadius: Style.radiusPopup
        property string cachedPath: ""
        readonly property size decodeSize: {
          const px = Math.ceil(baseHeight * (Screen.devicePixelRatio || 1));
          return Qt.size(px, px);
        }

        width: baseWidth
        height: galleryGrid.height

        Component.onCompleted: {
          if (ImagingUi.initialized) {
            ImagingUi.getThumbnail(modelData, function (path, success) {
              if (thumbDelegate)
                thumbDelegate.cachedPath = success ? path : modelData;
            });
          } else {
            cachedPath = modelData;
          }
        }

        Item {
          id: thumbBody
          width: thumbDelegate.baseWidth
          height: thumbDelegate.baseHeight
          anchors.left: parent.left
          anchors.verticalCenter: parent.verticalCenter

          // Rounded thumbnail using NImageRounded with caching
          NImageRounded {
            id: thumbImage
            anchors.fill: parent
            imagePath: thumbDelegate.cachedPath
            sourceSize: thumbDelegate.decodeSize
            radius: thumbDelegate.thumbRadius
            borderColor: selectedWallpaper === thumbDelegate.modelData ? Colors.mPrimary : Colors.mOutline
            borderWidth: selectedWallpaper === thumbDelegate.modelData ? 2 : 1
            imageFillMode: Image.PreserveAspectCrop
          }

          // Loading/error state background
          Rectangle {
            anchors.fill: parent
            color: Colors.overlay("idle")
            radius: thumbDelegate.thumbRadius
            visible: thumbImage.status === Image.Loading || thumbImage.status === Image.Error || thumbDelegate.cachedPath === ""

            NIcon {
              icon: "image"
              pointSize: Style.fontSizeL
              color: Colors.mOnSurfaceVariant
              anchors.centerIn: parent
            }
          }

          NBusyIndicator {
            anchors.centerIn: parent
            visible: thumbImage.status === Image.Loading || thumbDelegate.cachedPath === ""
            running: visible
            size: 18
          }

          // Hover overlay
          Rectangle {
            anchors.fill: parent
            radius: thumbDelegate.thumbRadius
            color: Colors.mPrimary
            opacity: hoverHandler.hovered ? 0.1 : 0
          }

          // Selection badge
          Rectangle {
            visible: selectedWallpaper === thumbDelegate.modelData
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            anchors.margins: Style.marginS
            width: Style.checkBadgeSize
            height: Style.checkBadgeSize
            radius: width / 2
            color: Colors.mPrimary

            NIcon {
              icon: "check"
              pointSize: Style.fontSizeS
              color: Colors.mOnPrimary
              anchors.centerIn: parent
            }
          }

          HoverHandler {
            id: hoverHandler
          }

          TapHandler {
            onTapped: {
              selectedWallpaper = thumbDelegate.modelData;
              wallpaperChanged(thumbDelegate.modelData);
            }
          }
        }
      }
    }

    // Vertical mouse wheel scrolls the horizontal strip via contentX.
    // Item-level wheelEvent, not WheelHandler: PointerHandler wheel delivery
    // is dead on the nosdshell-background layer surface under niri (see
    // NListView). Declared after the grid so it is the topmost leaf;
    // NoButton keeps thumbnail clicks flowing through.
    MouseArea {
      anchors.fill: parent
      acceptedButtons: Qt.NoButton
      onWheel: event => {
        const flick = galleryGrid;
        if (!flick) {
          event.accepted = false;
          return;
        }
        const delta = event.pixelDelta.x !== 0 || event.pixelDelta.y !== 0 ? (event.pixelDelta.y !== 0 ? event.pixelDelta.y : event.pixelDelta.x) : (event.angleDelta.y !== 0 ? event.angleDelta.y : event.angleDelta.x);
        // Move opposite of wheel to scroll content to the right for wheel down
        const step = -delta;
        const maxX = Math.max(0, flick.contentWidth - flick.width);
        let newX = flick.contentX + step;
        if (newX < 0)
          newX = 0;
        if (newX > maxX)
          newX = maxX;
        flick.contentX = newX;
        event.accepted = true;
      }
    }
  }

  // Helpful info card
  Rectangle {
    Layout.fillWidth: true
    Layout.preferredHeight: Style.setupInfoCardHeight
    color: Colors.overlay("idle")
    radius: Style.radiusPopup
    opacity: 0.4
    visible: filteredWallpapers.length === 0

    RowLayout {
      anchors.fill: parent
      anchors.margins: Style.marginL
      spacing: Style.marginM

      NIcon {
        icon: "folder-open"
        pointSize: Style.fontSizeL
        color: Colors.mOnSurfaceVariant
      }

      ColumnLayout {
        Layout.fillWidth: true
        spacing: Style.marginXS
        NText {
          text: filteredWallpapers.length === 0 && selectedDirectory !== "" ? I18n.tr("setup.wallpaper.none-in-dir") : I18n.tr("setup.wallpaper.no-dir")
          pointSize: Style.fontSizeM
          font.weight: Style.fontWeightSemiBold
          color: Colors.mOnSurfaceVariant
        }
        NText {
          text: selectedDirectory !== "" ? I18n.tr("setup.wallpaper.no-valid", {
                                                     "dir": selectedDirectory
                                                   }) : I18n.tr("setup.wallpaper.choose-dir")
          pointSize: Style.fontSizeS
          color: Colors.mOnSurfaceVariant
          wrapMode: Text.WordWrap
          Layout.fillWidth: true
          opacity: 0.8
        }
      }
    }
  }

  // Directory selection
  ColumnLayout {
    Layout.fillWidth: true
    spacing: Style.marginM

    NTextInputButton {
      id: wallpaperPathInput
      label: I18n.tr("setup.wallpaper.dir-label")
      description: I18n.tr("setup.wallpaper.dir-description")
      text: selectedDirectory
      buttonIcon: "folder-open"
      buttonTooltip: I18n.tr("setup.wallpaper.dir-browse")
      Layout.fillWidth: true
      onInputTextChanged: text => {
        selectedDirectory = text;
        directoryChanged(text);
      }
      onButtonClicked: directoryPicker.open()
    }
  }

  // Internal properties and functions
  property list<string> wallpapersList: []
  property list<string> filteredWallpapers: []

  function updateFilteredWallpapers() {
    filteredWallpapers = wallpapersList;
  }

  function refreshWallpapers() {
    if (!selectedDirectory || selectedDirectory === "") {
      wallpapersList = [];
      filteredWallpapers = [];
      return;
    }
    if (typeof WallpaperUi !== "undefined" && WallpaperUi.getWallpapersList) {
      var wallpapers = WallpaperUi.getWallpapersList(Screen.name);
      wallpapersList = wallpapers;
      updateFilteredWallpapers();
      if (wallpapersList.length > 0 && selectedWallpaper === "") {
        selectedWallpaper = wallpapersList[0];
      }
    } else {
      readDirectoryImages(selectedDirectory);
    }
  }

  function readDirectoryImages(directoryPath) {
    // Build find command args dynamically from ImagingUi filters
    var filters = ImagingUi.imageFilters;
    var findArgs = ["find", directoryPath, "-type", "f", "("];
    for (var i = 0; i < filters.length; i++) {
      if (i > 0) {
        findArgs.push("-o");
      }
      findArgs.push("-iname");
      findArgs.push(filters[i]);
    }
    findArgs.push(")");
    directoryScanner.command = findArgs;
    directoryScanner.running = true;
    return [];
  }

  onSelectedDirectoryChanged: {
    if (typeof Settings !== "undefined" && Settings.data && Settings.data.wallpaper) {
      Settings.data.wallpaper.directory = selectedDirectory;
    }
    if (typeof WallpaperUi !== "undefined" && WallpaperUi.refreshWallpapersList) {
      WallpaperUi.refreshWallpapersList();
    }
    Qt.callLater(refreshWallpapers);
  }

  Connections {
    target: WallpaperUi
    enabled: typeof WallpaperUi !== "undefined"
    function onWallpaperListChanged(screenName, count) {
      if (screenName === Screen.name) {
        Qt.callLater(refreshWallpapers);
      }
    }
  }

  Timer {
    id: initialRefreshTimer
    interval: 1000
    running: false
    repeat: false
    onTriggered: refreshWallpapers()
  }

  Component.onCompleted: {
    if (typeof Settings !== "undefined" && Settings.data && Settings.data.wallpaper && Settings.data.wallpaper.directory) {
      selectedDirectory = Settings.data.wallpaper.directory;
    } else {
      selectedDirectory = Quickshell.env("HOME") + "/Pictures/Wallpapers";
    }
    if (typeof WallpaperUi !== "undefined" && WallpaperUi.currentWallpaper) {
      selectedWallpaper = WallpaperUi.currentWallpaper;
    }
    initialRefreshTimer.start();
  }

  NFilePicker {
    id: directoryPicker
    selectionMode: "folders"
    title: I18n.tr("setup.wallpaper.dir-select-title")
    initialPath: selectedDirectory || Quickshell.env("HOME") + "/Pictures"
    onAccepted: paths => {
      if (paths.length > 0) {
        selectedDirectory = paths[0];
        directoryChanged(paths[0]);
      }
    }
  }

  Process {
    id: directoryScanner
    command: []
    running: false
    stdout: StdioCollector {}
    stderr: StdioCollector {}
    onExited: function (exitCode) {
      if (exitCode === 0) {
        var lines = stdout.text.split('\n');
        var images = [];
        for (var i = 0; i < lines.length; i++) {
          var line = lines[i].trim();
          if (line !== '') {
            images.push(line);
          }
        }
        wallpapersList = images;
        updateFilteredWallpapers();
        if (wallpapersList.length > 0 && selectedWallpaper === "") {
          selectedWallpaper = wallpapersList[0];
        }
      }
    }
  }
}

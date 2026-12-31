import Qt.labs.folderlistmodel
import QtQuick
import QtQuick.Controls
import Quickshell
import qs.Commons
import qs.Services.UI
import qs.Widgets

// DDE trash widget: user-trash / user-trash-full themed icon reflecting
// $XDG_DATA_HOME/Trash/files, left click opens trash:///, context menu
// offers Open and a confirmed "Empty trash" (gio trash --empty).
NIconButton {
  id: root

  property ShellScreen screen

  // Widget properties passed from Bar.qml for per-instance settings
  property string widgetId: ""
  property string section: ""
  property int sectionWidgetIndex: -1
  property int sectionWidgetsCount: 0

  readonly property string screenName: screen ? screen.name : ""
  readonly property bool efficientMode: Settings.data.dock.mode === "efficient"
  // "fashion" = DDE fashion dock presentation (square item, icon at 0.8)
  property string dockPresentation: ""
  readonly property bool fashionMode: dockPresentation === "fashion"
  readonly property bool onShellSurface: efficientMode || fashionMode

  readonly property string dataHome: Quickshell.env("XDG_DATA_HOME") || (Quickshell.env("HOME") + "/.local/share")
  readonly property string trashDir: dataHome + "/Trash"
  readonly property string trashFilesDir: trashDir + "/files"
  readonly property string trashDirUrl: "file://" + trashDir
  readonly property string trashFilesUrl: "file://" + trashFilesDir

  readonly property bool isFull: trashFilesPresent && trashFilesModel.count > 0

  baseSize: fashionMode ? Style.dockPluginCellSize : (efficientMode ? Style.dockPluginSize : Style.getCapsuleHeightForScreen(screenName))
  bgSize: fashionMode ? Style.dockPluginTileSize : -1
  applyUiScale: false
  customRadius: onShellSurface ? Style.radiusPopup : Style.radiusWindow
  icon: isFull ? "trash-x" : "trash"
  iconSource: onShellSurface ? ThemeIcons.symbolicOnly(isFull ? "user-trash-full" : "user-trash") : ""
  recolorIcon: onShellSurface
  iconRatio: fashionMode ? 0.45 : (efficientMode ? 16.0 / baseSize : 0.48)
  colorBg: fashionMode ? (Settings.data.dock.fusedPlugins ? "transparent" : Colors.overlay("subtle")) : (efficientMode ? "transparent" : Style.capsuleColor)
  colorFg: onShellSurface ? Colors.onShell : Colors.mOnSurface
  border.color: Style.capsuleBorderColor
  border.width: fashionMode ? 0 : Style.capsuleBorderWidth
  tooltipText: I18n.tr("tooltips.trash")
  tooltipDirection: BarService.getTooltipDirection(screenName, root.section === "dock")
  onClicked: root.openTrash()
  onRightClicked: PanelService.showContextMenu(contextMenu, root, screen)

  function openTrash() {
    Quickshell.execDetached(["xdg-open", "trash:///"]);
  }

  // 回收站目录的创建、丢弃文件、清空都由目录事件（FolderListModel 内部的
  // QFileSystemWatcher）驱动，不再每 5 秒 fork 一个 ls。
  // 目录不存在时 FolderListModel 会退回临时默认目录并且不再重读它，所以每
  // 一级都先用上一级的列举确认存在（indexOf），确认后才把下一级挂上来；
  // isFull 也只在 files 确认存在时才读计数（否则读到的是默认目录的条目）。
  readonly property bool trashDirPresent: {
    const n = dataHomeModel.count; // 列举变化后重新求值：indexOf 不建立绑定依赖
    return n >= 0 && dataHomeModel.indexOf(trashDirUrl) !== -1;
  }

  readonly property bool trashFilesPresent: {
    const n = trashDirModel.count;
    return n >= 0 && trashDirModel.indexOf(trashFilesUrl) !== -1;
  }

  FolderListModel {
    id: dataHomeModel
    folder: "file://" + root.dataHome
    showDirs: true
    showFiles: false
    showDotAndDotDot: false
  }

  FolderListModel {
    id: trashDirModel
    folder: root.trashDirPresent ? root.trashDirUrl : ""
    showDirs: true
    showFiles: false
    showDotAndDotDot: false
  }

  FolderListModel {
    id: trashFilesModel
    folder: root.trashFilesPresent ? root.trashFilesUrl : ""
    showDirs: true
    showFiles: true
    // ls -A 会列出隐藏项，删掉隐藏文件也算回收站非空。
    showHidden: true
    showDotAndDotDot: false
  }

  NPopupContextMenu {
    id: contextMenu

    model: [
      {
        "label": I18n.tr("actions.open-trash"),
        "action": "open",
        "icon": "trash"
      },
      {
        "label": I18n.tr("actions.empty-trash"),
        "action": "empty-trash",
        "icon": "trash-x"
      },
    ]

    onTriggered: action => {
      contextMenu.close();
      PanelService.closeContextMenu(screen);
      if (action === "open") {
        root.openTrash();
      } else if (action === "empty-trash") {
        PanelService.showContextMenu(confirmMenu, root, screen);
      }
    }
  }

  // Confirmation step for the destructive action
  NPopupContextMenu {
    id: confirmMenu

    model: [
      {
        "label": I18n.tr("actions.confirm-empty-trash"),
        "action": "confirm-empty",
        "icon": "trash-x"
      },
      {
        "label": I18n.tr("common.cancel"),
        "action": "cancel",
        "icon": "x"
      },
    ]

    onTriggered: action => {
      confirmMenu.close();
      PanelService.closeContextMenu(screen);
      if (action === "confirm-empty") {
        Quickshell.execDetached(["gio", "trash", "--empty"]);
      }
    }
  }
}

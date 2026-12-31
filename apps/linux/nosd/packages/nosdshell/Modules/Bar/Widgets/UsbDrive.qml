import Nosd.Core 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import qs.Commons
import qs.Modules.Bar.Extras
import qs.Services.UI
import qs.Widgets

Item {
  id: root
  objectName: "usbDriveWidget"

  property ShellScreen screen

  // Widget properties passed from Bar.qml for per-instance settings
  property string widgetId: ""
  property string section: ""
  property int sectionWidgetIndex: -1
  property int sectionWidgetsCount: 0
  // "fashion" = DDE fashion dock presentation (icon-only tile)
  property string dockPresentation: ""
  readonly property bool fashionMode: dockPresentation === "fashion"

  property var widgetMetadata: BarWidgetRegistry.widgetMetadata[widgetId] ?? {}
  readonly property string screenName: screen ? screen.name : ""
  property var widgetSettings: {
    if (section && sectionWidgetIndex >= 0 && screenName) {
      var widgets = Settings.getBarWidgetsForScreen(screenName)[section];
      if (widgets && sectionWidgetIndex < widgets.length) {
        return widgets[sectionWidgetIndex];
      }
    }
    return {};
  }

  readonly property string iconColorKey: widgetSettings.iconColor !== undefined ? widgetSettings.iconColor : widgetMetadata.iconColor

  readonly property var storageData: NosdCore.topic("hardware.storage").data
  readonly property int storageRev: NosdCore.topic("hardware.storage").rev
  readonly property var storageModel: NosdCore.listModel("hardware.storage")
  readonly property var devices: {
    const rev = root.storageRev;
    if (rev < 0)
      return [];
    const rows = [];
    for (let i = 0; i < root.storageModel.count; ++i) {
      const row = root.storageModel.get(i);
      if (row)
        rows.push(row);
    }
    return rows;
  }
  readonly property int totalDevices: root.devices.length
  readonly property int mountedCount: root.devices.filter(device => device && device.mounted === true).length
  readonly property bool shouldShow: root.storageData.available === true && root.totalDevices > 0

  visible: root.shouldShow
  implicitWidth: button.implicitWidth
  implicitHeight: button.implicitHeight

  NosdSubscription {
    topics: ["hardware.storage"]
    active: true
  }

  function _target(device) {
    return device ? (device.key || device.device || device.path || "") : "";
  }

  function unmountAll() {
    for (let i = 0; i < root.devices.length; ++i) {
      const device = root.devices[i];
      if (device && device.mounted === true) {
        NosdCore.call("storage.unmount", {
          "path": root._target(device)
        });
      }
    }
  }

  function ejectAll() {
    const seen = ({});
    for (let i = 0; i < root.devices.length; ++i) {
      const device = root.devices[i];
      if (!device)
        continue;
      const drive = device.drivePath || root._target(device);
      if (!drive || seen[drive])
        continue;
      seen[drive] = true;
      NosdCore.call("storage.eject", {
        "path": drive
      });
    }
  }

  function togglePanel() {
    const panel = PanelService.getPanel("usbDrivePanel", root.screen);
    if (!panel)
      return;
    if (!panel.isPanelOpen)
      NosdCore.call("storage.refresh", {});
    panel.toggle(root);
  }

  NPopupContextMenu {
    id: contextMenu

    model: [
      {
        "label": I18n.tr("common.refresh"),
        "action": "refresh",
        "icon": "refresh"
      },
      {
        "label": I18n.tr("usb-drive.unmount-all"),
        "action": "unmount-all",
        "icon": "player-eject",
        "enabled": root.mountedCount > 0
      },
      {
        "label": I18n.tr("usb-drive.eject-all"),
        "action": "eject-all",
        "icon": "player-eject",
        "enabled": root.totalDevices > 0
      },
      {
        "label": I18n.tr("actions.widget-settings"),
        "action": "widget-settings",
        "icon": "settings"
      }
    ]

    onTriggered: action => {
      contextMenu.close();
      PanelService.closeContextMenu(root.screen);
      if (action === "refresh") {
        NosdCore.call("storage.refresh", {});
      } else if (action === "unmount-all") {
        root.unmountAll();
      } else if (action === "eject-all") {
        root.ejectAll();
      } else if (action === "widget-settings") {
        BarService.openWidgetSettings(root.screen, root.section, root.sectionWidgetIndex, root.widgetId, root.widgetSettings);
      }
    }
  }

  NIconButton {
    id: button
    objectName: "usbDriveButton"
    anchors.fill: parent
    visible: root.shouldShow
    baseSize: root.fashionMode ? Style.dockPluginCellSize : Style.getCapsuleHeightForScreen(root.screen?.name)
    bgSize: root.fashionMode ? Style.dockPluginTileSize : -1
    applyUiScale: false
    customRadius: root.fashionMode ? Style.radiusPopup : Style.radiusWindow
    iconRatio: root.fashionMode ? 0.45 : 0.48
    icon: "usb"
    tooltipText: I18n.tr("usb-drive.mounted-count", {
      "mounted": root.mountedCount,
      "total": root.totalDevices
    })
    tooltipDirection: BarService.getTooltipDirection(root.screen?.name, root.section === "dock")
    colorBg: root.fashionMode ? (Settings.data.dock.fusedPlugins ? "transparent" : Colors.overlay("subtle")) : (root.mountedCount > 0 ? Colors.mPrimary : Style.capsuleColor)
    colorFg: root.fashionMode ? Colors.onShell : (root.mountedCount > 0 ? Colors.mOnPrimary : Colors.resolveColorKey(root.iconColorKey))
    border.color: Style.capsuleBorderColor
    border.width: root.fashionMode ? 0 : Style.capsuleBorderWidth
    onClicked: root.togglePanel()
    onRightClicked: PanelService.showContextMenu(contextMenu, button, root.screen)
  }

  Rectangle {
    visible: root.shouldShow && root.totalDevices > 0
    anchors.right: parent.right
    anchors.bottom: parent.bottom
    width: Math.max(Style.marginL, badgeText.implicitWidth + Style.marginXXS)
    height: width
    radius: width / 2
    color: Colors.accent

    NText {
      id: badgeText
      anchors.centerIn: parent
      text: String(root.totalDevices)
      pointSize: Style.fontSizeXXS
      color: Colors.mOnPrimary
    }
  }
}

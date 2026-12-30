import Nosd.Core 1.0
import QtQuick
import QtQuick.Controls
import Quickshell
import qs.Commons
import qs.Modules.Bar.Extras
import qs.Modules.Panels.Settings // For SettingsPanel
import qs.Services.Networking
import qs.Services.UI
import qs.Widgets

Item {
  id: root

  readonly property var networkState: NosdCore.topic("network.state").data
  readonly property bool airplaneModeEnabled: root.networkState.airplaneModeEnabled === true
  readonly property var bluetoothState: NosdCore.topic("bluetooth.state").data
  readonly property bool bluetoothAvailable: root.bluetoothState.available === true
  readonly property bool bluetoothEnabled: root.bluetoothState.enabled === true
  readonly property int bluetoothDevicesRev: NosdCore.topic("bluetooth.devices").rev
  readonly property var connectedDevices: {
    const rev = root.bluetoothDevicesRev;
    if (rev < 0)
      return [];
    const model = NosdCore.listModel("bluetooth.devices");
    const rows = [];
    for (let i = 0; i < model.count; ++i) {
      const row = model.get(i);
      if (row && row.group === "connected")
        rows.push(row);
    }
    return rows;
  }

  NosdSubscription {
    topics: ["network.state", "bluetooth.state", "bluetooth.devices"]
    active: true
  }

  property ShellScreen screen

  // Widget properties passed from Bar.qml for per-instance settings
  property string widgetId: ""
  property string section: ""
  property int sectionWidgetIndex: -1
  property int sectionWidgetsCount: 0

  property var widgetMetadata: BarWidgetRegistry.widgetMetadata[widgetId] ?? {}
  // Explicit screenName property ensures reactive binding when screen changes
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

  readonly property string barPosition: Settings.getBarPositionForScreen(screenName)
  readonly property bool isBarVertical: barPosition === "left" || barPosition === "right"
  readonly property bool efficientMode: Settings.data.dock.mode === "efficient"
  // "fashion" = DDE fashion dock presentation (square item, icon at 0.8)
  property string dockPresentation: ""
  readonly property bool fashionMode: dockPresentation === "fashion"
  readonly property string displayMode: widgetSettings.displayMode !== undefined ? widgetSettings.displayMode : widgetMetadata.displayMode
  readonly property string iconColorKey: widgetSettings.iconColor !== undefined ? widgetSettings.iconColor : widgetMetadata.iconColor
  readonly property string textColorKey: widgetSettings.textColor !== undefined ? widgetSettings.textColor : widgetMetadata.textColor

  implicitWidth: pill.width
  implicitHeight: pill.height

  NPopupContextMenu {
    id: contextMenu

    model: [
      {
        "label": root.bluetoothEnabled ? I18n.tr("actions.disable-bluetooth") : I18n.tr("actions.enable-bluetooth"),
        "action": "toggle-bluetooth",
        "icon": root.bluetoothEnabled ? "bluetooth-off" : "bluetooth",
        "enabled": !root.airplaneModeEnabled && root.bluetoothAvailable
      },
      {
        "label": I18n.tr("common.bluetooth") + " " + I18n.tr("tooltips.open-settings"),
        "action": "bluetooth-settings",
        "icon": "settings"
      },
      {
        "label": I18n.tr("actions.widget-settings"),
        "action": "widget-settings",
        "icon": "settings"
      },
    ]

    onTriggered: action => {
                   contextMenu.close();
                   PanelService.closeContextMenu(screen);

                   if (action === "toggle-bluetooth") {
                     if (root.bluetoothAvailable && !root.airplaneModeEnabled)
                       NosdCore.call("bluetooth.set_enabled", {
                         enabled: !root.bluetoothEnabled
                       });
                   } else if (action === "bluetooth-settings") {
                     SettingsPanelService.openToTab(SettingsPanel.Tab.Connections, 1, screen);
                   } else if (action === "widget-settings") {
                     BarService.openWidgetSettings(screen, section, sectionWidgetIndex, widgetId, widgetSettings);
                   }
                 }
  }

  BarPill {
    id: pill

    screen: root.screen
    oppositeDirection: BarService.getPillDirection(root)
    customIconColor: Colors.resolveColorKeyOptional(root.iconColorKey)
    customTextColor: Colors.resolveColorKeyOptional(root.textColorKey)
    icon: !root.bluetoothEnabled ? "bluetooth-off" : (root.connectedDevices.length > 0 ? "bluetooth-connected" : "bluetooth")
    dockPresentation: root.dockPresentation
    iconSource: {
      var resolve = ThemeIcons.symbolicOnlyAny;
      if (!root.efficientMode && !root.fashionMode)
        return "";
      if (!root.bluetoothEnabled)
        return resolve(["bluetooth-disabled"]);
      if (root.connectedDevices.length > 0)
        return resolve(["bluetooth-paired", "bluetooth-active"]);
      return resolve(["bluetooth-active"]);
    }
    text: {
      if (root.connectedDevices.length > 0)
        return BluetoothUi.displayName(root.connectedDevices[0]);
      return "";
    }
    suffix: {
      if (root.connectedDevices.length > 1)
        return ` + ${root.connectedDevices.length - 1}`;
      return "";
    }
    autoHide: false
    forceOpen: !isBarVertical && root.displayMode === "alwaysShow"
    forceClose: isBarVertical || root.displayMode === "alwaysHide" || text === ""
    onClicked: {
      var p = PanelService.getPanel("bluetoothPanel", screen);
      if (p)
        p.toggle(this);
    }
    onRightClicked: {
      PanelService.showContextMenu(contextMenu, pill, screen);
    }
    tooltipText: {
      if (PanelService.getPanel("bluetoothPanel", screen)?.isPanelOpen) {
        return "";
      }
      if (pill.text !== "") {
        return pill.text;
      }
      return I18n.tr("tooltips.bluetooth-devices");
    }
  }
}

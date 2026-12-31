import Nosd.Core 1.0
import QtQuick
import QtQuick.Controls
import Quickshell
import qs.Commons
import qs.Modules.Bar.Extras
import qs.Services.UI
import qs.Widgets

Item {
  id: root

  readonly property var vpnData: NosdCore.topic("network.vpn").data
  readonly property int vpnRev: NosdCore.topic("network.vpn").rev
  readonly property var vpnRows: {
    const rev = root.vpnRev;
    if (rev < 0) {
      return [];
    }
    const model = NosdCore.listModel("network.vpn");
    const rows = [];
    for (let i = 0; i < model.count; ++i) {
      rows.push(model.get(i));
    }
    return rows;
  }
  readonly property var activeConnections: root.vpnRows.filter(conn => conn.active === true)
  readonly property var inactiveConnections: root.vpnRows.filter(conn => conn.active !== true)
  readonly property bool hasActiveConnection: root.vpnData.hasActiveConnection === true
  readonly property string connectingUuid: root.vpnData.connectingUuid || ""

  NosdSubscription {
    topics: ["network.vpn"]
    active: true
  }

  function vpnNameByUuid(uuid) {
    for (let i = 0; i < root.vpnRows.length; ++i) {
      if (root.vpnRows[i].uuid === uuid) {
        return root.vpnRows[i].name;
      }
    }
    return "";
  }

  property ShellScreen screen

  property string widgetId: ""
  property string section: ""
  property int sectionWidgetIndex: -1
  property int sectionWidgetsCount: 0
  // "fashion" = DDE fashion dock presentation (icon-only tile)
  property string dockPresentation: ""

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
  readonly property string displayMode: widgetSettings.displayMode !== undefined ? widgetSettings.displayMode : widgetMetadata.displayMode
  readonly property string iconColorKey: widgetSettings.iconColor !== undefined ? widgetSettings.iconColor : widgetMetadata.iconColor
  readonly property string textColorKey: widgetSettings.textColor !== undefined ? widgetSettings.textColor : widgetMetadata.textColor

  implicitWidth: pill.width
  implicitHeight: pill.height

  NPopupContextMenu {
    id: contextMenu

    model: {
      const items = [];
      const active = root.activeConnections;
      for (let i = 0; i < active.length; ++i) {
        const conn = active[i];
        items.push({
                     "label": I18n.tr("actions.disconnect-vpn", {
                                        "name": conn.name
                                      }),
                     "action": "disconnect:" + conn.uuid,
                     "icon": "shield-off"
                   });
      }
      const inactive = root.inactiveConnections;
      for (let i = 0; i < inactive.length; ++i) {
        const conn = inactive[i];
        items.push({
                     "label": I18n.tr("actions.connect-vpn", {
                                        "name": conn.name
                                      }),
                     "action": "connect:" + conn.uuid,
                     "icon": "shield-lock"
                   });
      }
      items.push({
                   "label": I18n.tr("actions.widget-settings"),
                   "action": "widget-settings",
                   "icon": "settings"
                 });
      return items;
    }

    onTriggered: action => {
                   contextMenu.close();
                   PanelService.closeContextMenu(screen);

                   if (!action) {
                     return;
                   }
                   if (action === "widget-settings") {
                     BarService.openWidgetSettings(screen, section, sectionWidgetIndex, widgetId, widgetSettings);
                     return;
                   }
                   if (action.startsWith("connect:")) {
                     const uuid = action.substring("connect:".length);
                     NosdCore.call("vpn.connect", {
                                     uuid: uuid
                                   });
                     return;
                   }
                   if (action.startsWith("disconnect:")) {
                     const uuid = action.substring("disconnect:".length);
                     NosdCore.call("vpn.disconnect", {
                                     uuid: uuid
                                   });
                   }
                 }
  }

  BarPill {
    id: pill

    screen: root.screen
    dockPresentation: root.dockPresentation
    oppositeDirection: BarService.getPillDirection(root)
    customIconColor: Colors.resolveColorKeyOptional(root.iconColorKey)
    customTextColor: Colors.resolveColorKeyOptional(root.textColorKey)
    icon: root.hasActiveConnection ? "shield-lock" : "shield"
    text: {
      if (root.activeConnections.length > 0) {
        return root.activeConnections[0].name;
      }
      if (root.connectingUuid) {
        const pendingName = root.vpnNameByUuid(root.connectingUuid);
        if (pendingName) {
          return pendingName;
        }
      }
      return "";
    }
    suffix: {
      if (root.activeConnections.length > 1) {
        return ` + ${root.activeConnections.length - 1}`;
      }
      return "";
    }
    autoHide: false
    forceOpen: !isBarVertical && root.displayMode === "alwaysShow"
    forceClose: isBarVertical || root.displayMode === "alwaysHide" || !pill.text
    onRightClicked: {
      PanelService.showContextMenu(contextMenu, pill, screen);
    }
    tooltipText: {
      if (pill.text !== "") {
        return pill.text;
      }
      return I18n.tr("tooltips.manage-vpn");
    }
  }
}

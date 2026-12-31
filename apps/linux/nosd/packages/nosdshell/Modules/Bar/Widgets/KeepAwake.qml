import Nosd.Core 1.0
import QtQuick
import QtQuick.Layouts
import Quickshell
import qs.Commons
import qs.Modules.Bar.Extras
import qs.Services.Power
import qs.Services.UI
import qs.Widgets

Item {
  id: root

  property ShellScreen screen

  // Widget properties passed from Bar.qml for per-instance settings
  property string widgetId: ""
  property string section: ""
  property int sectionWidgetIndex: -1
  property int sectionWidgetsCount: 0
  // "fashion" = DDE fashion dock presentation (icon-only tile)
  property string dockPresentation: ""

  property var widgetMetadata: BarWidgetRegistry.widgetMetadata[widgetId] ?? {}
  // Explicit screenName property ensures reactive binding when screen changes
  readonly property string screenName: screen ? screen.name : ""
  property var widgetSettings: Settings.getWidgetSettings(screenName, section, sectionWidgetIndex)

  readonly property string barPosition: Settings.getBarPositionForScreen(screenName)
  readonly property bool isBarVertical: barPosition === "left" || barPosition === "right"
  readonly property string iconColorKey: widgetSettings.iconColor !== undefined ? widgetSettings.iconColor : widgetMetadata.iconColor
  readonly property string textColorKey: widgetSettings.textColor !== undefined ? widgetSettings.textColor : widgetMetadata.textColor

  readonly property var inhibitData: NosdCore.topic("hardware.inhibit").data
  readonly property bool isInhibited: root.inhibitData.inhibited === true

  implicitWidth: pill.width
  implicitHeight: pill.height

  BarWidgetSettingsMenu {
    id: contextMenu

    widget: root
  }

  BarPill {
    id: pill

    screen: root.screen
    dockPresentation: root.dockPresentation
    text: KeepAwakeTimer.timeout == null ? "" : Time.formatVagueHumanReadableDuration(KeepAwakeTimer.timeout)
    oppositeDirection: BarService.getPillDirection(root)
    customIconColor: Colors.resolveColorKeyOptional(root.iconColorKey)
    customTextColor: Colors.resolveColorKeyOptional(root.textColorKey)
    icon: root.isInhibited ? "keep-awake-on" : "keep-awake-off"
    tooltipText: I18n.tr("tooltips.keep-awake")
    onClicked: KeepAwakeTimer.manualToggle()
    onRightClicked: {
      PanelService.showContextMenu(contextMenu, pill, screen);
    }
    forceOpen: KeepAwakeTimer.timeout !== null
    forceClose: KeepAwakeTimer.timeout == null
    onWheel: function (delta) {
      var sign = delta > 0 ? 1 : -1;
      // the offset makes scrolling down feel symmetrical to scrolling up
      var timeout = KeepAwakeTimer.timeout - (delta < 0 ? 60 : 0);
      if (timeout == null || timeout < 600) {
        delta = 60; // <= 10m, increment at 1m interval
      } else if (timeout >= 600 && timeout < 1800) {
        delta = 300; // >= 10m, increment at 5m interval
      } else if (timeout >= 1800 && timeout < 3600) {
        delta = 600; // >= 30m, increment at 10m interval
      } else if (timeout >= 3600) {
        delta = 1800; // > 1h, increment at 30m interval
      }

      KeepAwakeTimer.changeTimeout(delta * sign);
    }
  }
}

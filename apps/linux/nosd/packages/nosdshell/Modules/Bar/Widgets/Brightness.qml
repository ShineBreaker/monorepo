import Nosd.Core 1.0
import QtQuick
import QtQuick.Controls
import Quickshell
import qs.Commons
import qs.Modules.Bar.Extras
import qs.Modules.Panels.Settings
import qs.Services.Hardware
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
  readonly property string displayMode: (widgetSettings.displayMode !== undefined) ? widgetSettings.displayMode : widgetMetadata.displayMode
  readonly property string iconColorKey: widgetSettings.iconColor !== undefined ? widgetSettings.iconColor : widgetMetadata.iconColor
  readonly property string textColorKey: widgetSettings.textColor !== undefined ? widgetSettings.textColor : widgetMetadata.textColor
  readonly property bool applyToAllMonitors: widgetSettings.applyToAllMonitors !== undefined ? widgetSettings.applyToAllMonitors : widgetMetadata.applyToAllMonitors
  readonly property bool reverseScroll: Settings.data.general.reverseScroll

  readonly property var brightnessState: NosdCore.topic("hardware.brightness").data
  readonly property int brightnessRev: NosdCore.topic("hardware.brightness").rev
  readonly property var brightnessDevice: {
    const rev = root.brightnessRev;
    if (!root.screen || rev < 0)
      return null;
    return HardwareUi.brightnessDeviceForScreen(NosdCore.listModel("hardware.brightness"), root.brightnessState, root.screen.name, Settings.data.brightness.backlightDeviceMappings, Settings.data.brightness.enableDdcSupport);
  }

  function controllableTargets() {
    return HardwareUi.brightnessTargets(NosdCore.listModel("hardware.brightness"), root.brightnessState, Settings.data.brightness.enableDdcSupport);
  }

  visible: brightnessDevice !== null
  opacity: brightnessDevice !== null ? 1.0 : 0.0

  function getIcon() {
    const device = brightnessDevice;
    if (!device || isNaN(device.brightness))
      return "sun-off";
    const brightness = device.brightness;
    if (brightness <= 0.001)
      return "sun-off";
    return brightness <= 0.5 ? "brightness-low" : "brightness-high";
  }

  property var _brightnessMap: ({})

  // Connection used to open the pill when brightness changes
  Connections {
    target: NosdCore.topic("hardware.brightness")
    function onRevChanged() {
      Qt.callLater(() => {
        const nextMap = HardwareUi.brightnessDeviceMap(NosdCore.listModel("hardware.brightness"), root.brightnessState, Settings.data.brightness.enableDdcSupport);
        const hadBaseline = Object.keys(root._brightnessMap).length > 0;
        const changed = hadBaseline ? HardwareUi.changedBrightness(root._brightnessMap, nextMap) : null;
        root._brightnessMap = nextMap;
        if (!hadBaseline || changed === null)
          return;
        pill.show();
        hideTimerAfterChange.restart();
      });
    }
  }

  Timer {
    id: hideTimerAfterChange
    interval: 2500
    running: false
    repeat: false
    onTriggered: pill.hide()
  }

  NPopupContextMenu {
    id: contextMenu

    model: [
      {
        "label": I18n.tr("actions.open-display-settings"),
        "action": "open-display-settings",
        "icon": "sun"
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

                   if (action === "open-display-settings") {
                     SettingsPanelService.openToTab(SettingsPanel.Tab.Display, -1, screen);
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
    icon: getIcon()
    dockPresentation: root.dockPresentation
    iconSource: root.onShellSurface ? ThemeIcons.symbolicOnly(getIcon() === "sun-off" ? "display-brightness-off" : "display-brightness") : ""
    autoHide: false // Important to be false so we can hover as long as we want
    text: {
      const device = brightnessDevice;
      if (!device || isNaN(device.brightness))
        return "";
      return Math.round(device.brightness * 100);
    }
    suffix: text.length > 0 ? "%" : "-"
    forceOpen: displayMode === "alwaysShow"
    forceClose: displayMode === "alwaysHide"
    tooltipText: {
      const device = brightnessDevice;
      const panel = PanelService.getPanel("brightnessPanel", screen);
      if (panel?.isPanelOpen || !device || isNaN(device.brightness))
        return "";
      return I18n.tr("tooltips.brightness-at", {
                       "brightness": Math.round(device.brightness * 100)
                     });
    }

    onWheel: function (angle) {
      const device = brightnessDevice;
      if (!device)
        return;

      if (root.reverseScroll)
        angle *= -1;

      if (angle === 0)
        return;

      const step = Settings.data.brightness.brightnessStep / 100.0;
      const method = angle > 0 ? "hardware.increase_brightness" : "hardware.decrease_brightness";
      const targets = root.controllableTargets();
      const shouldApplyToAll = root.applyToAllMonitors && targets.length > 1;
      if (shouldApplyToAll) {
        for (let i = 0; i < targets.length; i++) {
          NosdCore.call(method, {
            "step": step,
            "device": targets[i].device
          });
        }
      } else {
        NosdCore.call(method, {
          "step": step,
          "device": device.device
        });
      }
    }

    onClicked: PanelService.getPanel("brightnessPanel", screen)?.toggle(this)

    onRightClicked: {
      PanelService.showContextMenu(contextMenu, pill, screen);
    }
  }
}

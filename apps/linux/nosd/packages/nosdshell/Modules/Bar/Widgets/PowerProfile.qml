import Nosd.Core 1.0
import QtQuick
import QtQuick.Layouts
import Quickshell
import qs.Commons
import qs.Services.Hardware
import qs.Services.Power
import qs.Services.UI
import qs.Widgets

NIconButton {
  id: root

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
  readonly property var profileData: NosdCore.topic("hardware.power_profile").data
  readonly property int profileRev: NosdCore.topic("hardware.power_profile").rev
  readonly property bool profilesAvailable: root.profileRev >= 0 && root.profileData.available === true
  readonly property string activeProfile: root.profilesAvailable ? (root.profileData.activeProfile || "balanced") : ""

  function cycleProfile() {
    if (!root.profilesAvailable)
      return;
    const next = HardwareUi.nextPowerProfile(root.activeProfile, false);
    if (next !== root.activeProfile) {
      NosdCore.call("hardware.set_power_profile", {
        "profile": next
      });
    }
  }

  baseSize: fashionMode ? Style.dockPluginCellSize : Style.getCapsuleHeightForScreen(screen?.name)
  bgSize: fashionMode ? Style.dockPluginTileSize : -1
  applyUiScale: false
  customRadius: fashionMode ? Style.radiusPopup : Style.radiusWindow
  iconRatio: fashionMode ? 0.45 : 0.48
  visible: root.profilesAvailable
  icon: HardwareUi.powerProfileIcon(root.activeProfile, root.profilesAvailable)
  tooltipText: I18n.tr("tooltips.power-profile", {
                         "profile": HardwareUi.powerProfileName(root.activeProfile, root.profilesAvailable)
                       })
  tooltipDirection: BarService.getTooltipDirection(screen?.name, root.section === "dock")
  colorBg: fashionMode ? (Settings.data.dock.fusedPlugins ? "transparent" : Colors.overlay("subtle")) : ((root.activeProfile === "balanced") ? Style.capsuleColor : Colors.mPrimary)
  colorFg: fashionMode ? Colors.onShell : ((root.activeProfile === "balanced") ? Colors.resolveColorKey(iconColorKey) : Colors.mOnPrimary)
  border.color: Style.capsuleBorderColor
  border.width: fashionMode ? 0 : Style.capsuleBorderWidth
  onClicked: root.cycleProfile()

  NPopupContextMenu {
    id: contextMenu

    model: [
      {
        "label": I18n.tr("actions.widget-settings"),
        "action": "widget-settings",
        "icon": "settings"
      },
    ]

    onTriggered: action => {
      contextMenu.close();
      PanelService.closeContextMenu(screen);

      if (action === "widget-settings") {
        BarService.openWidgetSettings(screen, section, sectionWidgetIndex, widgetId, widgetSettings);
      }
    }
  }

  onRightClicked: {
    PanelService.showContextMenu(contextMenu, root, screen);
  }
}

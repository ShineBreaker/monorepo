import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import Quickshell.Services.UPower
import qs.Commons
import qs.Modules.Bar.Extras
import qs.Services.Hardware
import qs.Services.Networking
import qs.Services.UI
import qs.Widgets

Item {
  id: root

  objectName: "batteryWidget"

  property ShellScreen screen

  // Widget properties passed from Bar.qml for per-instance settings
  property string widgetId: ""
  property string section: ""
  property int sectionWidgetIndex: -1
  property int sectionWidgetsCount: 0

  property var widgetMetadata: BarWidgetRegistry.widgetMetadata[widgetId] ?? {}
  // Explicit screenName property ensures reactive binding when screen changes
  readonly property string screenName: screen ? screen.name : ""
  property var widgetSettings: Settings.getWidgetSettings(screenName, section, sectionWidgetIndex)

  readonly property string barPosition: Settings.getBarPositionForScreen(screenName)
  readonly property bool isBarVertical: barPosition === "left" || barPosition === "right"
  readonly property real capsuleHeight: Style.getCapsuleHeightForScreen(screenName)

  readonly property bool efficientMode: Settings.data.dock.mode === "efficient"
  // "fashion" = DDE fashion dock presentation (square item, icon at 0.8)
  property string dockPresentation: ""
  readonly property bool fashionMode: dockPresentation === "fashion"
  readonly property string displayMode: widgetSettings.displayMode !== undefined ? widgetSettings.displayMode : widgetMetadata.displayMode

  // DDE battery icon: *-symbolic theme icon by charge level only (never the
  // colored variant — DDE battery icons are monochrome), glyph fallback.
  function symbolicBatterySource() {
    var candidates = [];
    if (root.isCharging || root.isPluggedIn) {
      var bucket = Math.max(0, Math.min(100, Math.round(root.percent / 10) * 10));
      candidates = ["battery-level-" + bucket + "-charging-symbolic", "battery-full-charging-symbolic", "battery-good-charging-symbolic"];
    } else {
      var bucket2 = Math.max(10, Math.min(100, Math.round(root.percent / 10) * 10));
      candidates = ["battery-level-" + bucket2 + "-symbolic", (root.percent > 60) ? "battery-full-symbolic" : (root.percent > 30 ? "battery-good-symbolic" : (root.percent > 10 ? "battery-low-symbolic" : "battery-caution-symbolic"))];
    }
    for (var i = 0; i < candidates.length; i++) {
      if (ThemeIcons.iconExists(candidates[i]))
        return ThemeIcons.iconFromName(candidates[i], "");
    }
    return "";
  }
  // The graphic capsule is a status-bar presentation; on the taskbar (both
  // dock modes) the plugin is always the standard icon (+percent) pill —
  // gxde-dock pluginwidget.cpp draws only the themed battery icon, no
  // capsule, and an opaque capsule among bare plugin icons reads foreign.
  readonly property bool useGraphicMode: (displayMode === "graphic" || displayMode === "graphic-clean") && !fashionMode && !efficientMode

  readonly property bool hideIfNotDetected: widgetSettings.hideIfNotDetected !== undefined ? widgetSettings.hideIfNotDetected : widgetMetadata.hideIfNotDetected
  readonly property bool hideIfIdle: widgetSettings.hideIfIdle !== undefined ? widgetSettings.hideIfIdle : widgetMetadata.hideIfIdle

  // Check if selected device is actually present/connected
  readonly property bool isReady: BatteryService.isDeviceReady(selectedDevice)
  readonly property bool isPresent: BatteryService.isDevicePresent(selectedDevice)
  readonly property real percent: isReady ? BatteryService.getPercentage(selectedDevice) : -1
  readonly property bool isCharging: isReady ? BatteryService.isCharging(selectedDevice) : false
  readonly property bool isPluggedIn: isReady ? BatteryService.isPluggedIn(selectedDevice) : false
  readonly property bool isLowBattery: isReady ? BatteryService.isLowBattery(selectedDevice) : false
  readonly property bool isCriticalBattery: isReady ? BatteryService.isCriticalBattery(selectedDevice) : false

  // State tint for the plugin icon and percentage text (DESIGN §1.9):
  // plugged in (charging or full) -> positive green, at/below
  // batteryWarningThreshold -> alert.
  // Transparent while normal/unavailable so the regular on-shell color wins.
  readonly property color stateColor: !isReady ? "transparent" : ((isCharging || isPluggedIn) ? Colors.positive : ((isLowBattery || isCriticalBattery) ? Colors.alert : "transparent"))

  readonly property bool reverseScroll: Settings.data.general.reverseScroll
  property int wheelAccumulator: 0
  // Wheel over the battery adjusts this screen's display brightness.
  property var brightnessMonitor: {
    var _ = BrightnessService.monitors; // reactive dependency
    var __ = BrightnessService.ddcMonitors; // reactive dependency
    if (!screen)
      return null;
    return BrightnessService.getMonitorForScreen(screen) ?? null;
  }

  function adjustBrightness(delta) {
    var monitor = brightnessMonitor;
    if (!monitor || !monitor.brightnessControlAvailable)
      return;

    // Hide tooltip as soon as the user starts scrolling to adjust brightness
    TooltipService.hide();

    if (root.reverseScroll)
      delta *= -1;

    wheelAccumulator += delta;
    if (wheelAccumulator >= 120) {
      wheelAccumulator = 0;
      monitor.increaseBrightness();
    } else if (wheelAccumulator <= -120) {
      wheelAccumulator = 0;
      monitor.decreaseBrightness();
    }
  }

  // Visibility: show if hideIfNotDetected is false, or if battery is ready
  readonly property bool shouldShow: !hideIfNotDetected || (isReady && (hideIfIdle ? !isPluggedIn : true))
  readonly property string deviceNativePath: widgetSettings.deviceNativePath !== undefined ? widgetSettings.deviceNativePath : widgetMetadata.deviceNativePath
  // Live projections for the battery panel: the panel reads them off
  // panelID (= this instance), so they must stay bindings — a value snapshot
  // freezes at injection time and never follows widgetSettings writes.
  readonly property bool showPowerProfiles: widgetSettings.showPowerProfiles !== undefined ? widgetSettings.showPowerProfiles : widgetMetadata.showPowerProfiles
  readonly property bool showPerformanceMode: widgetSettings.showPerformanceMode !== undefined ? widgetSettings.showPerformanceMode : widgetMetadata.showPerformanceMode
  readonly property var selectedDevice: BatteryService.isDevicePresent(BatteryService.findDevice(deviceNativePath)) ? BatteryService.findDevice(deviceNativePath) : null

  readonly property var tooltipContent: {
    if (!isReady || !isPresent) {
      return I18n.tr("battery.no-battery-detected");
    }

    let rows = [];
    const isInternal = selectedDevice.isLaptopBattery;
    if (isInternal) {
      // Show charge percentage
      rows.push([I18n.tr("battery.battery-level"), `${percent}%`]);

      let timeText = BatteryService.getTimeRemainingText(selectedDevice);
      if (timeText) {
        const colonIdx = timeText.indexOf(":");
        if (colonIdx >= 0) {
          rows.push([timeText.substring(0, colonIdx).trim(), timeText.substring(colonIdx + 1).trim()]);
        } else {
          rows.push([timeText, ""]);
        }
      }

      let rateText = BatteryService.getRateText(selectedDevice);
      if (!isPluggedIn && rateText) {
        const colonIdx = rateText.indexOf(":");
        if (colonIdx >= 0) {
          rows.push([rateText.substring(0, colonIdx).trim(), rateText.substring(colonIdx + 1).trim()]);
        } else {
          rows.push([rateText, ""]);
        }
      }

      // Show battery health if supported (check actual battery, not DisplayDevice)
      let healthDevice = selectedDevice.healthSupported ? selectedDevice : (BatteryService.laptopBatteries.length > 0 ? BatteryService.laptopBatteries[0] : null);
      if (healthDevice && healthDevice.healthSupported) {
        rows.push([I18n.tr("battery.battery-health"), `${Math.round(healthDevice.healthPercentage)}%`]);
      }
    } else if (selectedDevice) {
      // External / Peripheral Device (Phone, Keyboard, Mouse, Gamepad, Headphone etc.)
      let name = BatteryService.getDeviceName(selectedDevice);
      rows.push([name, `${percent}%`]);
    }

    // If we are showing the main laptop battery, append external devices
    if (isInternal) {
      var external = BatteryService.bluetoothBatteries;
      if (external.length > 0) {
        if (rows.length > 0) {
          rows.push(["---", "---"]); // Separator
        }
        for (var j = 0; j < external.length; j++) {
          var dev = external[j];
          var dName = BatteryService.getDeviceName(dev);
          var dPct = BatteryService.getPercentage(dev);
          rows.push([dName, `${dPct}%`]);
        }
      }
    }

    return rows;
  }

  visible: shouldShow
  opacity: shouldShow ? 1.0 : 0.0

  implicitWidth: useGraphicMode ? capsule.width : pill.width
  implicitHeight: useGraphicMode ? capsule.height : pill.height

  BarWidgetSettingsMenu {
    id: contextMenu

    widget: root
  }

  // ==================== GRAPHIC MODE ====================

  // Capsule background (graphic mode only)
  Rectangle {
    id: capsule
    visible: root.useGraphicMode
    anchors.centerIn: nBattery
    width: root.isBarVertical ? root.capsuleHeight : nBattery.width + Style.margin2S
    height: root.isBarVertical ? nBattery.height + Style.margin2S : root.capsuleHeight
    radius: Math.min(Style.radiusWindow, width / 2)
    color: graphicMouseArea.containsMouse ? Colors.mHover : Style.capsuleColor
    border.color: Style.capsuleBorderColor
    border.width: Style.capsuleBorderWidth
  }

  NBattery {
    id: nBattery
    visible: root.useGraphicMode
    anchors.centerIn: parent
    baseSize: (Style.getBarHeightForScreen(root.screenName) / root.capsuleHeight) * Style.fontSizeXXS
    showPercentageText: root.displayMode !== "graphic-clean"
    vertical: root.isBarVertical
    percentage: root.percent
    ready: root.isReady
    charging: root.isCharging
    pluggedIn: root.isPluggedIn
    low: root.isLowBattery
    critical: root.isCriticalBattery
    baseColor: graphicMouseArea.containsMouse ? Colors.mOnHover : Colors.mOnSurface
    textColor: graphicMouseArea.containsMouse ? Colors.mHover : Colors.mSurface
    chargingColor: Colors.positive
  }

  MouseArea {
    id: graphicMouseArea
    visible: root.useGraphicMode
    anchors.fill: parent
    hoverEnabled: true
    acceptedButtons: Qt.LeftButton | Qt.RightButton
    cursorShape: Qt.PointingHandCursor
    onEntered: {
      if (!getBatteryPanel()?.isPanelOpen && root.tooltipContent) {
        TooltipService.show(root, root.tooltipContent, BarService.getTooltipDirection(root.screen?.name, root.section === "dock"));
        tooltipRefreshTimer.start();
      }
    }
    onExited: {
      tooltipRefreshTimer.stop();
      TooltipService.hide();
    }
    onClicked: mouse => {
      TooltipService.hide();
      if (mouse.button === Qt.RightButton) {
        PanelService.showContextMenu(contextMenu, nBattery, screen);
      } else {
        toggleBatteryPanel();
      }
    }
    onWheel: wheel => {
      root.adjustBrightness(wheel.angleDelta.y);
      wheel.accepted = true;
    }
  }

  Timer {
    id: tooltipRefreshTimer
    interval: 1000
    repeat: true
    onTriggered: {
      if (graphicMouseArea.containsMouse) {
        TooltipService.updateText(root.tooltipContent);
      }
    }
  }

  // ==================== ICON MODE ====================

  BarPill {
    id: pill
    visible: !root.useGraphicMode
    screen: root.screen
    oppositeDirection: BarService.getPillDirection(root)
    icon: BatteryService.getIcon(root.percent, root.isCharging, root.isPluggedIn, root.isReady)
    dockPresentation: root.dockPresentation
    iconSource: root.fashionMode || root.efficientMode ? root.symbolicBatterySource() : ""
    text: root.isReady ? root.percent : "-"
    suffix: "%"
    autoHide: false
    // DDE battery plugin: icon plus percentage text
    forceOpen: root.efficientMode ? root.isReady : (root.isReady && root.displayMode === "icon-always")
    forceClose: root.efficientMode ? !root.isReady : (root.displayMode === "icon-only" || !root.isReady)
    // DDE: no colored fills on plugin items — the state shows as a tint on
    // the icon and percentage text (gxde-dock power assets color the same).
    customBackgroundColor: "transparent"
    customTextIconColor: root.stateColor
    customIconColor: root.stateColor
    customTextColor: root.stateColor
    tooltipText: !getBatteryPanel()?.isPanelOpen ? root.tooltipContent : ""
    onClicked: toggleBatteryPanel()
    onRightClicked: PanelService.showContextMenu(contextMenu, pill, screen)
    onWheel: function (delta) {
      root.adjustBrightness(delta);
    }
  }

  // ==================== SHARED ====================

  function getBatteryPanel() {
    var panel = PanelService.getPanel("batteryPanel", screen);
    if (panel) {
      // Hand the panel the live instance: showPowerProfiles/showPerformanceMode
      // stay reactive on it, while a plain {key: value} snapshot would freeze.
      panel.panelID = root;
    }
    return panel;
  }

  function toggleBatteryPanel() {
    getBatteryPanel()?.toggle(root);
  }
}

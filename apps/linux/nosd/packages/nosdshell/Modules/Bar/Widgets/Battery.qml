import Nosd.Core 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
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

  readonly property var batteryState: NosdCore.topic("hardware.battery").data
  readonly property var batteryModel: NosdCore.listModel("hardware.battery")
  readonly property var bluetoothModel: NosdCore.listModel("bluetooth.devices")
  readonly property int batteryRev: NosdCore.topic("hardware.battery").rev
  readonly property int bluetoothRev: NosdCore.topic("bluetooth.devices").rev
  readonly property real warningThreshold: Settings.data.systemMonitor.batteryWarningThreshold
  readonly property real criticalThreshold: Settings.data.systemMonitor.batteryCriticalThreshold
  readonly property var laptopBatteries: {
    const rev = root.batteryRev;
    if (rev < 0)
      return [];
    return HardwareUi.batteryLaptopDevices(root.batteryModel);
  }
  readonly property var bluetoothBatteries: {
    const rev = root.bluetoothRev;
    const bRev = root.batteryRev;
    if (rev < 0 || bRev < 0)
      return [];
    return HardwareUi.bluetoothBatteryDevices(root.bluetoothModel, rev);
  }
  readonly property string deviceNativePath: widgetSettings.deviceNativePath !== undefined ? widgetSettings.deviceNativePath : widgetMetadata.deviceNativePath
  readonly property var selectedDevice: {
    const rev = root.batteryRev;
    const btRev = root.bluetoothRev;
    if (rev < 0 || btRev < 0)
      return null;
    const device = HardwareUi.findBatteryDevice(root.batteryModel, root.batteryState, root.bluetoothModel, btRev, root.deviceNativePath);
    return HardwareUi.isBatteryPresent(device) ? device : null;
  }
  // Check if selected device is actually present/connected
  readonly property bool isReady: HardwareUi.isBatteryReady(selectedDevice)
  readonly property bool isPresent: HardwareUi.isBatteryPresent(selectedDevice)
  readonly property real percent: isReady ? HardwareUi.batteryPercentage(selectedDevice) : -1
  readonly property bool isCharging: isReady ? HardwareUi.isBatteryCharging(selectedDevice) : false
  readonly property bool isPluggedIn: isReady ? HardwareUi.isBatteryPluggedIn(selectedDevice) : false
  readonly property bool isLowBattery: isReady ? HardwareUi.isBatteryLow(selectedDevice, root.warningThreshold, root.criticalThreshold) : false
  readonly property bool isCriticalBattery: isReady ? HardwareUi.isBatteryCritical(selectedDevice, root.criticalThreshold) : false

  // State tint for the plugin icon and percentage text (DESIGN §1.9):
  // plugged in (charging or full) -> positive green, at/below
  // batteryWarningThreshold -> alert.
  // Transparent while normal/unavailable so the regular on-shell color wins.
  readonly property color stateColor: !isReady ? "transparent" : ((isCharging || isPluggedIn) ? Colors.positive : ((isLowBattery || isCriticalBattery) ? Colors.alert : "transparent"))

  readonly property bool reverseScroll: Settings.data.general.reverseScroll
  property int wheelAccumulator: 0
  // Wheel over the battery adjusts this screen's display brightness.
  readonly property var brightnessDevice: {
    const rev = NosdCore.topic("hardware.brightness").rev;
    if (rev < 0 || !screen)
      return null;
    return HardwareUi.brightnessDeviceForScreen(NosdCore.listModel("hardware.brightness"), NosdCore.topic("hardware.brightness").data, screen.name, Settings.data.brightness.backlightDeviceMappings, Settings.data.brightness.enableDdcSupport);
  }

  function adjustBrightness(delta) {
    const device = root.brightnessDevice;
    if (!device)
      return;

    // Hide tooltip as soon as the user starts scrolling to adjust brightness
    TooltipService.hide();

    if (root.reverseScroll)
      delta *= -1;

    wheelAccumulator += delta;
    const payload = {
      "step": Settings.data.brightness.brightnessStep / 100.0,
      "device": device.device
    };
    if (wheelAccumulator >= 120) {
      wheelAccumulator = 0;
      NosdCore.call("hardware.increase_brightness", payload);
    } else if (wheelAccumulator <= -120) {
      wheelAccumulator = 0;
      NosdCore.call("hardware.decrease_brightness", payload);
    }
  }

  // Visibility: show if hideIfNotDetected is false, or if battery is ready
  readonly property bool shouldShow: !hideIfNotDetected || (isReady && (hideIfIdle ? !isPluggedIn : true))
  // Live projections for the battery panel: the panel reads them off
  // panelID (= this instance), so they must stay bindings — a value snapshot
  // freezes at injection time and never follows widgetSettings writes.
  readonly property bool showPowerProfiles: widgetSettings.showPowerProfiles !== undefined ? widgetSettings.showPowerProfiles : widgetMetadata.showPowerProfiles
  readonly property bool showPerformanceMode: widgetSettings.showPerformanceMode !== undefined ? widgetSettings.showPerformanceMode : widgetMetadata.showPerformanceMode

  readonly property var tooltipContent: {
    if (!isReady || !isPresent) {
      return I18n.tr("battery.no-battery-detected");
    }

    let rows = [];
    const isInternal = selectedDevice.isLaptopBattery;
    if (isInternal) {
      // Show charge percentage
      rows.push([I18n.tr("battery.battery-level"), `${percent}%`]);

      let timeText = HardwareUi.batteryTimeRemainingText(selectedDevice);
      if (timeText) {
        const colonIdx = timeText.indexOf(":");
        if (colonIdx >= 0) {
          rows.push([timeText.substring(0, colonIdx).trim(), timeText.substring(colonIdx + 1).trim()]);
        } else {
          rows.push([timeText, ""]);
        }
      }

      let rateText = HardwareUi.batteryRateText(selectedDevice);
      if (!isPluggedIn && rateText) {
        const colonIdx = rateText.indexOf(":");
        if (colonIdx >= 0) {
          rows.push([rateText.substring(0, colonIdx).trim(), rateText.substring(colonIdx + 1).trim()]);
        } else {
          rows.push([rateText, ""]);
        }
      }

      // Show battery health if supported (check actual battery, not DisplayDevice)
      let healthDevice = selectedDevice.healthSupported ? selectedDevice : (root.laptopBatteries.length > 0 ? root.laptopBatteries[0] : null);
      if (healthDevice && healthDevice.healthSupported) {
        rows.push([I18n.tr("battery.battery-health"), `${Math.round(healthDevice.healthPercentage)}%`]);
      }
    } else if (selectedDevice) {
      // External / Peripheral Device (Phone, Keyboard, Mouse, Gamepad, Headphone etc.)
      let name = HardwareUi.batteryDeviceName(selectedDevice, root.laptopBatteries.length);
      rows.push([name, `${percent}%`]);
    }

    // If we are showing the main laptop battery, append external devices
    if (isInternal) {
      var external = root.bluetoothBatteries;
      if (external.length > 0) {
        if (rows.length > 0) {
          rows.push(["---", "---"]); // Separator
        }
        for (var j = 0; j < external.length; j++) {
          var dev = external[j];
          var dName = HardwareUi.batteryDeviceName(dev, root.laptopBatteries.length);
          var dPct = HardwareUi.batteryPercentage(dev);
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
      if (!PanelService.isPanelOpen("batteryPanel", screen) && root.tooltipContent) {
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
    icon: HardwareUi.batteryIcon(root.percent, root.isCharging, root.isPluggedIn, root.isReady)
    dockPresentation: root.dockPresentation
    iconSource: root.fashionMode || root.efficientMode ? root.symbolicBatterySource() : ""
    text: root.isReady ? root.percent : "-"
    suffix: "%"
    autoHide: false
    // DDE battery widget: icon plus percentage text
    forceOpen: root.efficientMode ? root.isReady : (root.isReady && root.displayMode === "icon-always")
    forceClose: root.efficientMode ? !root.isReady : (root.displayMode === "icon-only" || !root.isReady)
    // DDE: no colored fills on plugin items — the state shows as a tint on
    // the icon and percentage text (gxde-dock power assets color the same).
    customBackgroundColor: "transparent"
    customTextIconColor: root.stateColor
    customIconColor: root.stateColor
    customTextColor: root.stateColor
    tooltipText: !PanelService.isPanelOpen("batteryPanel", screen) ? root.tooltipContent : ""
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

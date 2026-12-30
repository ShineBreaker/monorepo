import Nosd.Core 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Window
import Quickshell
import Quickshell.Io
import qs.Commons
import qs.Modules.Bar.Extras
import qs.Modules.Panels.Settings
import qs.Services.System
import qs.Services.UI
import qs.Widgets

Item {
  id: root

  property ShellScreen screen

  readonly property var sysstat: NosdCore.topic("sysstat").data
  readonly property bool effectivelyVisible: root.visible && Window.window && Window.window.visible

  // Widget properties passed from Bar.qml for per-instance settings
  property string widgetId: ""
  property string section: ""
  property int sectionWidgetIndex: -1
  property int sectionWidgetsCount: 0
  // "fashion" = DDE fashion dock presentation (icon-only tile)
  property string dockPresentation: ""
  readonly property bool fashionMode: dockPresentation === "fashion"

  property var widgetMetadata: BarWidgetRegistry.widgetMetadata[widgetId] ?? {}
  // Explicit screenName property ensures reactive binding when screen changes
  readonly property string screenName: screen ? screen.name : ""
  property var widgetSettings: Settings.getWidgetSettings(screenName, section, sectionWidgetIndex)

  readonly property string barPosition: Settings.getBarPositionForScreen(screenName)
  readonly property bool isVertical: barPosition === "left" || barPosition === "right"
  readonly property real capsuleHeight: Style.getCapsuleHeightForScreen(screenName)
  readonly property real barFontSize: Style.getBarFontSizeForScreen(screenName)

  readonly property bool compactMode: widgetSettings.compactMode !== undefined ? widgetSettings.compactMode : widgetMetadata.compactMode
  readonly property string iconColorKey: widgetSettings.iconColor !== undefined ? widgetSettings.iconColor : widgetMetadata.iconColor
  readonly property string textColorKey: widgetSettings.textColor !== undefined ? widgetSettings.textColor : widgetMetadata.textColor

  readonly property bool useMonospaceFont: widgetSettings.useMonospaceFont !== undefined ? widgetSettings.useMonospaceFont : widgetMetadata.useMonospaceFont
  readonly property bool usePadding: !compactMode && !isVertical && useMonospaceFont && ((widgetSettings.usePadding !== undefined) ? widgetSettings.usePadding : widgetMetadata.usePadding)

  readonly property bool showCpuUsage: (widgetSettings.showCpuUsage !== undefined) ? widgetSettings.showCpuUsage : widgetMetadata.showCpuUsage
  readonly property bool showCpuCores: (widgetSettings.showCpuCores !== undefined) ? widgetSettings.showCpuCores : widgetMetadata.showCpuCores
  readonly property bool showCpuFreq: (widgetSettings.showCpuFreq !== undefined) ? widgetSettings.showCpuFreq : widgetMetadata.showCpuFreq
  readonly property bool showCpuTemp: (widgetSettings.showCpuTemp !== undefined) ? widgetSettings.showCpuTemp : widgetMetadata.showCpuTemp
  readonly property bool showGpuTemp: (widgetSettings.showGpuTemp !== undefined) ? widgetSettings.showGpuTemp : widgetMetadata.showGpuTemp
  readonly property bool showMemoryUsage: (widgetSettings.showMemoryUsage !== undefined) ? widgetSettings.showMemoryUsage : widgetMetadata.showMemoryUsage
  readonly property bool showMemoryAsPercent: (widgetSettings.showMemoryAsPercent !== undefined) ? widgetSettings.showMemoryAsPercent : widgetMetadata.showMemoryAsPercent
  readonly property bool showSwapUsage: (widgetSettings.showSwapUsage !== undefined) ? widgetSettings.showSwapUsage : widgetMetadata.showSwapUsage
  readonly property bool showNetworkStats: (widgetSettings.showNetworkStats !== undefined) ? widgetSettings.showNetworkStats : widgetMetadata.showNetworkStats
  readonly property bool showDiskUsage: (widgetSettings.showDiskUsage !== undefined) ? widgetSettings.showDiskUsage : widgetMetadata.showDiskUsage
  readonly property bool showDiskUsageAsPercent: (widgetSettings.showDiskUsageAsPercent !== undefined) ? widgetSettings.showDiskUsageAsPercent : widgetMetadata.showDiskUsageAsPercent
  readonly property bool showDiskAvailable: (widgetSettings.showDiskAvailable !== undefined) ? widgetSettings.showDiskAvailable : widgetMetadata.showDiskAvailable
  readonly property bool showLoadAverage: (widgetSettings.showLoadAverage !== undefined) ? widgetSettings.showLoadAverage : widgetMetadata.showLoadAverage
  readonly property string diskPath: (widgetSettings.diskPath !== undefined) ? widgetSettings.diskPath : widgetMetadata.diskPath

  readonly property real cpuUsage: root.sysstat.cpuUsage || 0
  readonly property var coresUsage: root.sysstat.coresUsage || []
  readonly property string cpuFreq: root.sysstat.cpuFreq || "0.0GHz"
  readonly property real cpuFreqRatio: root.sysstat.cpuFreqRatio || 0
  readonly property real cpuTemp: root.sysstat.cpuTemp || 0
  readonly property bool gpuAvailable: root.sysstat.gpuAvailable === true
  readonly property real gpuTemp: root.sysstat.gpuTemp || 0
  readonly property real memPercent: root.sysstat.memPercent || 0
  readonly property real memGb: root.sysstat.memGb || 0
  readonly property real swapPercent: root.sysstat.swapPercent || 0
  readonly property real swapGb: root.sysstat.swapGb || 0
  readonly property real swapTotalGb: root.sysstat.swapTotalGb || 0
  readonly property var diskPercents: root.sysstat.diskPercents || ({})
  readonly property var diskAvailPercents: root.sysstat.diskAvailPercents || ({})
  readonly property var diskUsedGb: root.sysstat.diskUsedGb || ({})
  readonly property var diskAvailableGb: root.sysstat.diskAvailableGb || ({})
  readonly property var diskSizeGb: root.sysstat.diskSizeGb || ({})
  readonly property real rxSpeed: root.sysstat.rxSpeed || 0
  readonly property real txSpeed: root.sysstat.txSpeed || 0
  readonly property real loadAvg1: root.sysstat.loadAvg1 || 0
  readonly property real loadAvg5: root.sysstat.loadAvg5 || 0
  readonly property real loadAvg15: root.sysstat.loadAvg15 || 0
  readonly property int nproc: root.sysstat.nproc || 0

  readonly property NosdRingSeries rxSeries: NosdCore.ringSeries("sysstat.net_rx_history")
  readonly property NosdRingSeries txSeries: NosdCore.ringSeries("sysstat.net_tx_history")
  readonly property real rxMaxSpeed: Math.max(root.rxSeries.count > 0 ? root.rxSeries.max : 0, 1000000)
  readonly property real txMaxSpeed: Math.max(root.txSeries.count > 0 ? root.txSeries.max : 0, 512000)
  readonly property real rxRatio: root.rxMaxSpeed > 0 ? Math.min(1, root.rxSpeed / root.rxMaxSpeed) : 0
  readonly property real txRatio: root.txMaxSpeed > 0 ? Math.min(1, root.txSpeed / root.txMaxSpeed) : 0

  readonly property color cpuColor: SysStatUi.cpuColor(root.sysstat)
  readonly property color tempColor: SysStatUi.tempColor(root.sysstat)
  readonly property color gpuColor: SysStatUi.gpuColor(root.sysstat)
  readonly property color memColor: SysStatUi.memColor(root.sysstat)
  readonly property color swapColor: SysStatUi.swapColor(root.sysstat)
  readonly property string fontFamily: useMonospaceFont ? Settings.data.ui.fontFixed : Settings.data.ui.fontDefault

  readonly property int paddingPercent: usePadding ? String("100%").length : 0
  readonly property int paddingTemp: usePadding ? String("999°").length : 0
  readonly property int paddingCpuFreq: usePadding ? String("9.9").length : 0
  readonly property int paddingSpeed: usePadding ? String("9999G").length : 0

  readonly property real iconSize: Style.toOdd(capsuleHeight * 0.48)
  readonly property real miniGaugeWidth: Math.max(3, Style.toOdd(root.iconSize * 0.25))

  // Content dimensions for implicit sizing
  readonly property real contentWidth: isVertical ? capsuleHeight : Math.round(mainGrid.implicitWidth + Style.margin2M)
  readonly property real contentHeight: isVertical ? Math.round(mainGrid.implicitHeight + Style.margin2M) : capsuleHeight

  readonly property color iconColor: Colors.resolveColorKey(iconColorKey)
  readonly property color textColor: Colors.resolveColorKey(textColorKey)

  // Size: use implicit width/height
  // BarWidgetLoader sets explicit width/height to extend click area
  implicitWidth: fashionMode ? Style.dockPluginCellSize : contentWidth
  implicitHeight: fashionMode ? Style.dockPluginCellSize : contentHeight

  NosdSubscription {
    topics: ["sysstat", "sysstat.net_rx_history", "sysstat.net_tx_history"]
    active: root.effectivelyVisible && !(PanelService.lockScreen?.active ?? false)
  }

  function openExternalMonitor() {
    Quickshell.execDetached(["sh", "-c", Settings.data.systemMonitor.externalMonitor]);
  }

  // Build comprehensive tooltip text with all stats
  function buildTooltipContent() {
    let rows = [];

    // CPU
    rows.push([I18n.tr("system-monitor.cpu-usage"), `${Math.round(root.cpuUsage)}% (${root.cpuFreq.replace(/[^0-9.]/g, "")} GHz)`]);
    if (showCpuCores) {
      root.coresUsage.forEach((usage, core) => rows.push(["  " + I18n.tr("system-monitor.core-usage", {
                                                                                         "id": core
                                                                                       }), `${Math.round(usage)}%`]));
    }

    if (root.cpuTemp > 0) {
      rows.push([I18n.tr("system-monitor.cpu-temp"), `${Math.round(root.cpuTemp)}°C`]);
    }

    // GPU (if available)
    if (root.gpuAvailable) {
      rows.push([I18n.tr("system-monitor.gpu-temp"), `${Math.round(root.gpuTemp)}°C`]);
    }

    // Load Average
    if (root.loadAvg1 >= 0) {
      rows.push([I18n.tr("system-monitor.load-average"), `${root.loadAvg1.toFixed(2)} · ${root.loadAvg5.toFixed(2)} · ${root.loadAvg15.toFixed(2)}`]);
    }

    // Memory
    rows.push([I18n.tr("common.memory"), `${Math.round(root.memPercent)}% (${root.memGb.toFixed(1)} GiB)`]);

    // Swap (if available)
    if (root.swapTotalGb > 0) {
      rows.push([I18n.tr("bar.system-monitor.swap-usage-label"), `${Math.round(root.swapPercent)}% (${root.swapGb.toFixed(1)} GiB)`]);
    }

    // Network
    rows.push([I18n.tr("system-monitor.download-speed"), `${SysStatUi.formatSpeed(root.rxSpeed).replace(/([0-9.]+)([A-Za-z]+)/, "$1 $2")}` + "/s"]);
    rows.push([I18n.tr("system-monitor.upload-speed"), `${SysStatUi.formatSpeed(root.txSpeed).replace(/([0-9.]+)([A-Za-z]+)/, "$1 $2")}` + "/s"]);

    // Disk
    const diskPercent = root.diskPercents[diskPath];
    if (diskPercent !== undefined) {
      const usedGb = root.diskUsedGb[diskPath] || 0;
      const sizeGb = root.diskSizeGb[diskPath] || 0;
      const availGb = root.diskAvailableGb[diskPath] || 0;
      rows.push([I18n.tr("system-monitor.disk"), `${diskPercent}% (${usedGb.toFixed(1)} / ${sizeGb.toFixed(1)} GB)`]);
      rows.push([I18n.tr("common.available"), `${availGb.toFixed(1)} GB`]);
    }

    return rows;
  }

  // Visibility-aware warning/critical states (delegates to service)
  readonly property bool cpuWarning: showCpuUsage && SysStatUi.cpuWarning(root.sysstat)
  readonly property bool cpuCritical: showCpuUsage && SysStatUi.cpuCritical(root.sysstat)
  readonly property bool tempWarning: showCpuTemp && SysStatUi.tempWarning(root.sysstat)
  readonly property bool tempCritical: showCpuTemp && SysStatUi.tempCritical(root.sysstat)
  readonly property bool gpuWarning: showGpuTemp && SysStatUi.gpuWarning(root.sysstat)
  readonly property bool gpuCritical: showGpuTemp && SysStatUi.gpuCritical(root.sysstat)
  readonly property bool memWarning: showMemoryUsage && SysStatUi.memWarning(root.sysstat)
  readonly property bool memCritical: showMemoryUsage && SysStatUi.memCritical(root.sysstat)
  readonly property bool swapWarning: showSwapUsage && SysStatUi.swapWarning(root.sysstat)
  readonly property bool swapCritical: showSwapUsage && SysStatUi.swapCritical(root.sysstat)
  readonly property bool diskWarning: showDiskUsage && SysStatUi.diskWarning(root.sysstat, diskPath)
  readonly property bool diskCritical: showDiskUsage && SysStatUi.diskCritical(root.sysstat, diskPath)

  BarWidgetSettingsMenu {
    id: contextMenu

    widget: root

    extraModel: [
      {
        "label": I18n.tr("system-monitor.title"),
        "action": "sysmon-settings",
        "icon": "settings"
      }
    ]

    onExtraActionTriggered: (action, item) => {
      if (action === "sysmon-settings") {
        let monitorCmd = Settings.data.systemMonitor.externalMonitor;
        if (monitorCmd && monitorCmd.trim() !== "") {
          openExternalMonitor();
        } else {
          SettingsPanelService.openToTab(SettingsPanel.Tab.System, 0, screen);
        }
      }
    }
  }

  // Visual capsule centered in parent
  Rectangle {
    id: visualCapsule
    visible: !root.fashionMode
    width: root.contentWidth
    height: root.contentHeight
    anchors.centerIn: parent
    radius: Style.radiusPopup
    color: Style.capsuleColor
    border.color: Style.capsuleBorderColor
    border.width: Style.capsuleBorderWidth

    // Mini gauge component for compact mode, vertical gauge that fills from bottom
    Component {
      id: miniGaugeComponent

      NLinearGauge {
        ratio: 0
        orientation: Qt.Vertical
        fillColor: Colors.mPrimary
        width: miniGaugeWidth
        height: iconSize
      }
    }

    GridLayout {
      id: mainGrid
      anchors.centerIn: parent
      flow: isVertical ? GridLayout.TopToBottom : GridLayout.LeftToRight
      rows: isVertical ? -1 : 1
      columns: isVertical ? 1 : -1
      rowSpacing: isVertical ? (compactMode ? Style.marginL : Style.marginXL) : 0
      columnSpacing: isVertical ? 0 : Style.marginM

      // CPU Usage Component
      Item {
        id: cpuUsageContainer
        implicitWidth: cpuUsageContent.implicitWidth
        implicitHeight: cpuUsageContent.implicitHeight
        Layout.preferredWidth: isVertical ? root.width : implicitWidth
        Layout.preferredHeight: compactMode ? implicitHeight : capsuleHeight
        Layout.alignment: isVertical ? Qt.AlignHCenter : Qt.AlignVCenter
        visible: showCpuUsage

        GridLayout {
          id: cpuUsageContent
          anchors.centerIn: parent

          property bool verticalDisplay: isVertical && (!compactMode || showCpuCores)
          flow: verticalDisplay ? GridLayout.TopToBottom : GridLayout.LeftToRight
          rows: verticalDisplay ? -1 : 1
          columns: verticalDisplay ? 1 : -1
          rowSpacing: Style.marginXS
          columnSpacing: Style.marginXS

          Item {
            Layout.preferredWidth: iconSize
            Layout.preferredHeight: (compactMode || isVertical) ? iconSize : capsuleHeight
            Layout.alignment: Qt.AlignCenter
            Layout.row: (isVertical && !compactMode) ? 1 : 0
            Layout.column: 0

            NIcon {
              icon: "cpu-usage"
              pointSize: iconSize
              applyUiScale: false
              x: Style.pixelAlignCenter(parent.width, width)
              y: Style.pixelAlignCenter(parent.height, contentHeight)
              color: (cpuWarning || cpuCritical) ? root.cpuColor : root.iconColor
            }
          }

          // Text mode
          NText {
            visible: !compactMode
            text: `${Math.round(root.cpuUsage)}%`.padStart(paddingPercent, " ")
            family: fontFamily
            pointSize: barFontSize
            applyUiScale: false
            Layout.alignment: Qt.AlignCenter
            horizontalAlignment: Text.AlignHCenter
            verticalAlignment: Text.AlignVCenter
            color: (cpuWarning || cpuCritical) ? root.cpuColor : root.textColor
            Layout.row: isVertical ? 0 : 0
            Layout.column: isVertical ? 0 : 1
          }

          // Compact mode general cpu
          Loader {
            active: compactMode && !showCpuCores
            visible: compactMode && !showCpuCores
            sourceComponent: miniGaugeComponent
            Layout.alignment: Qt.AlignCenter
            Layout.row: 0
            Layout.column: 1

            onLoaded: {
              item.ratio = Qt.binding(() => root.cpuUsage / 100);
              item.fillColor = Qt.binding(() => root.cpuColor);
            }
          }

          // Compact mode for cores
          Repeater {
            model: (compactMode && showCpuCores) ? root.coresUsage : []

            delegate: NLinearGauge {
              required property var modelData
              width: isVertical ? iconSize : miniGaugeWidth
              height: isVertical ? miniGaugeWidth : iconSize
              orientation: isVertical ? Qt.Horizontal : Qt.Vertical
              ratio: modelData / 100
              fillColor: SysStatUi.coreUsageColor(modelData)
            }
          }
        }
      }

      // CPU Frequency Component
      Item {
        id: cpuFreqContainer
        implicitWidth: cpuFreqContent.implicitWidth
        implicitHeight: cpuFreqContent.implicitHeight
        Layout.preferredWidth: isVertical ? root.width : implicitWidth
        Layout.preferredHeight: compactMode ? implicitHeight : capsuleHeight
        Layout.alignment: isVertical ? Qt.AlignHCenter : Qt.AlignVCenter
        visible: showCpuFreq && (!isVertical || compactMode)

        GridLayout {
          id: cpuFreqContent
          anchors.centerIn: parent
          flow: (isVertical && !compactMode) ? GridLayout.TopToBottom : GridLayout.LeftToRight
          rows: (isVertical && !compactMode) ? 2 : 1
          columns: (isVertical && !compactMode) ? 1 : 2
          rowSpacing: Style.marginXXS
          columnSpacing: Style.marginXS

          Item {
            Layout.preferredWidth: iconSize
            Layout.preferredHeight: (compactMode || isVertical) ? iconSize : capsuleHeight
            Layout.alignment: Qt.AlignCenter
            Layout.row: (isVertical && !compactMode) ? 1 : 0
            Layout.column: 0

            NIcon {
              icon: "cpu-usage"
              pointSize: iconSize
              applyUiScale: false
              x: Style.pixelAlignCenter(parent.width, width)
              y: Style.pixelAlignCenter(parent.height, contentHeight)
              color: root.iconColor
            }
          }

          // Text mode
          NText {
            visible: !compactMode
            text: root.cpuFreq.replace("Hz", "").replace(" ", "").padStart(paddingCpuFreq, " ")
            family: fontFamily
            pointSize: barFontSize
            applyUiScale: false
            Layout.alignment: Qt.AlignCenter
            horizontalAlignment: Text.AlignHCenter
            verticalAlignment: Text.AlignVCenter
            color: root.textColor
            Layout.row: isVertical ? 0 : 0
            Layout.column: isVertical ? 0 : 1
          }

          // Compact mode
          Loader {
            active: compactMode
            visible: compactMode
            sourceComponent: miniGaugeComponent
            Layout.alignment: Qt.AlignCenter
            Layout.row: 0
            Layout.column: 1

            onLoaded: {
              item.ratio = Qt.binding(() => root.cpuFreqRatio);
            }
          }
        }
      }

      // CPU Temperature Component
      Item {
        id: cpuTempContainer
        implicitWidth: cpuTempContent.implicitWidth
        implicitHeight: cpuTempContent.implicitHeight
        Layout.preferredWidth: isVertical ? root.width : implicitWidth
        Layout.preferredHeight: compactMode ? implicitHeight : capsuleHeight
        Layout.alignment: isVertical ? Qt.AlignHCenter : Qt.AlignVCenter
        visible: showCpuTemp

        GridLayout {
          id: cpuTempContent
          anchors.centerIn: parent
          flow: (isVertical && !compactMode) ? GridLayout.TopToBottom : GridLayout.LeftToRight
          rows: (isVertical && !compactMode) ? 2 : 1
          columns: (isVertical && !compactMode) ? 1 : 2
          rowSpacing: Style.marginXXS
          columnSpacing: Style.marginXS

          Item {
            Layout.preferredWidth: iconSize
            Layout.preferredHeight: (compactMode || isVertical) ? iconSize : capsuleHeight
            Layout.alignment: Qt.AlignCenter
            Layout.row: (isVertical && !compactMode) ? 1 : 0
            Layout.column: 0

            NIcon {
              icon: "cpu-temperature"
              pointSize: iconSize
              applyUiScale: false
              x: Style.pixelAlignCenter(parent.width, width)
              y: Style.pixelAlignCenter(parent.height, contentHeight)
              color: (tempWarning || tempCritical) ? root.tempColor : root.iconColor
            }
          }

          // Text mode
          NText {
            visible: !compactMode
            text: `${Math.round(root.cpuTemp)}°`.padStart(paddingTemp, " ")
            family: fontFamily
            pointSize: barFontSize
            applyUiScale: false
            Layout.alignment: Qt.AlignCenter
            horizontalAlignment: Text.AlignHCenter
            verticalAlignment: Text.AlignVCenter
            color: (tempWarning || tempCritical) ? root.tempColor : root.textColor
            Layout.row: isVertical ? 0 : 0
            Layout.column: isVertical ? 0 : 1
          }

          // Compact mode, mini gauge (to the right of icon)
          Loader {
            active: compactMode
            visible: compactMode
            sourceComponent: miniGaugeComponent
            Layout.alignment: Qt.AlignCenter
            Layout.row: 0
            Layout.column: 1

            onLoaded: {
              item.ratio = Qt.binding(() => root.cpuTemp / 100);
              item.fillColor = Qt.binding(() => root.tempColor);
            }
          }
        }
      }

      // GPU Temperature Component
      Item {
        id: gpuTempContainer
        implicitWidth: gpuTempContent.implicitWidth
        implicitHeight: gpuTempContent.implicitHeight
        Layout.preferredWidth: isVertical ? root.width : implicitWidth
        Layout.preferredHeight: compactMode ? implicitHeight : capsuleHeight
        Layout.alignment: isVertical ? Qt.AlignHCenter : Qt.AlignVCenter
        visible: showGpuTemp && root.gpuAvailable

        GridLayout {
          id: gpuTempContent
          anchors.centerIn: parent
          flow: (isVertical && !compactMode) ? GridLayout.TopToBottom : GridLayout.LeftToRight
          rows: (isVertical && !compactMode) ? 2 : 1
          columns: (isVertical && !compactMode) ? 1 : 2
          rowSpacing: Style.marginXXS
          columnSpacing: Style.marginXS

          Item {
            Layout.preferredWidth: iconSize
            Layout.preferredHeight: (compactMode || isVertical) ? iconSize : capsuleHeight
            Layout.alignment: Qt.AlignCenter
            Layout.row: (isVertical && !compactMode) ? 1 : 0
            Layout.column: 0

            NIcon {
              icon: "gpu-temperature"
              pointSize: iconSize
              applyUiScale: false
              x: Style.pixelAlignCenter(parent.width, width)
              y: Style.pixelAlignCenter(parent.height, contentHeight)
              color: (gpuWarning || gpuCritical) ? root.gpuColor : root.iconColor
            }
          }

          // Text mode
          NText {
            visible: !compactMode
            text: `${Math.round(root.gpuTemp)}°`.padStart(paddingTemp, " ")
            family: fontFamily
            pointSize: barFontSize
            applyUiScale: false
            Layout.alignment: Qt.AlignCenter
            horizontalAlignment: Text.AlignHCenter
            verticalAlignment: Text.AlignVCenter
            color: (gpuWarning || gpuCritical) ? root.gpuColor : root.textColor
            Layout.row: isVertical ? 0 : 0
            Layout.column: isVertical ? 0 : 1
          }

          // Compact mode
          Loader {
            active: compactMode
            visible: compactMode
            sourceComponent: miniGaugeComponent
            Layout.alignment: Qt.AlignCenter
            Layout.row: 0
            Layout.column: 1

            onLoaded: {
              item.ratio = Qt.binding(() => root.gpuTemp / 100);
              item.fillColor = Qt.binding(() => root.gpuColor);
            }
          }
        }
      }

      // Load Average Component
      Item {
        id: loadAvgContainer
        implicitWidth: loadAvgContent.implicitWidth
        implicitHeight: loadAvgContent.implicitHeight
        Layout.preferredWidth: isVertical ? root.width : implicitWidth
        Layout.preferredHeight: compactMode ? implicitHeight : capsuleHeight
        Layout.alignment: isVertical ? Qt.AlignHCenter : Qt.AlignVCenter
        visible: showLoadAverage && root.nproc > 0 && root.loadAvg1 > 0

        GridLayout {
          id: loadAvgContent
          anchors.centerIn: parent
          flow: (isVertical && !compactMode) ? GridLayout.TopToBottom : GridLayout.LeftToRight
          rows: (isVertical && !compactMode) ? 2 : 1
          columns: (isVertical && !compactMode) ? 1 : 2
          rowSpacing: Style.marginXXS
          columnSpacing: Style.marginXS

          Item {
            Layout.preferredWidth: iconSize
            Layout.preferredHeight: (compactMode || isVertical) ? iconSize : capsuleHeight
            Layout.alignment: Qt.AlignCenter
            Layout.row: (isVertical && !compactMode) ? 1 : 0
            Layout.column: 0

            NIcon {
              icon: "weight"
              pointSize: iconSize
              applyUiScale: false
              x: Style.pixelAlignCenter(parent.width, width)
              y: Style.pixelAlignCenter(parent.height, contentHeight)
              color: root.iconColor
            }
          }

          // Text mode
          NText {
            visible: !compactMode
            numeric: true
            text: `${root.loadAvg1.toFixed(1)}`.padStart(usePadding ? `${root.nproc.toFixed(1)}`.length : 0, " ")
            family: fontFamily
            pointSize: barFontSize
            applyUiScale: false
            Layout.alignment: Qt.AlignCenter
            horizontalAlignment: Text.AlignHCenter
            verticalAlignment: Text.AlignVCenter
            color: root.textColor
            Layout.row: isVertical ? 0 : 0
            Layout.column: isVertical ? 0 : 1
          }

          // Compact mode
          Loader {
            active: compactMode
            visible: compactMode
            sourceComponent: miniGaugeComponent
            Layout.alignment: Qt.AlignCenter
            Layout.row: 0
            Layout.column: 1

            onLoaded: {
              item.ratio = Qt.binding(() => Math.min(1, root.loadAvg1 / root.nproc));
            }
          }
        }
      }

      // Memory Usage Component
      Item {
        id: memoryContainer
        implicitWidth: memoryContent.implicitWidth
        implicitHeight: memoryContent.implicitHeight
        Layout.preferredWidth: isVertical ? root.width : implicitWidth
        Layout.preferredHeight: compactMode ? implicitHeight : capsuleHeight
        Layout.alignment: isVertical ? Qt.AlignHCenter : Qt.AlignVCenter
        visible: showMemoryUsage

        GridLayout {
          id: memoryContent
          anchors.centerIn: parent
          flow: (isVertical && !compactMode) ? GridLayout.TopToBottom : GridLayout.LeftToRight
          rows: (isVertical && !compactMode) ? 2 : 1
          columns: (isVertical && !compactMode) ? 1 : 2
          rowSpacing: Style.marginXXS
          columnSpacing: Style.marginXS

          Item {
            Layout.preferredWidth: iconSize
            Layout.preferredHeight: (compactMode || isVertical) ? iconSize : capsuleHeight
            Layout.alignment: Qt.AlignCenter
            Layout.row: (isVertical && !compactMode) ? 1 : 0
            Layout.column: 0

            NIcon {
              icon: "memory"
              pointSize: iconSize
              applyUiScale: false
              x: Style.pixelAlignCenter(parent.width, width)
              y: Style.pixelAlignCenter(parent.height, contentHeight)
              color: (memWarning || memCritical) ? root.memColor : root.iconColor
            }
          }

          // Text mode
          NText {
            visible: !compactMode
            text: SysStatUi.formatRamDisplay(root.sysstat, {
                                                       percent: showMemoryAsPercent,
                                                       padding: usePadding
                                                     })
            family: fontFamily
            pointSize: barFontSize
            applyUiScale: false
            Layout.alignment: Qt.AlignCenter
            horizontalAlignment: Text.AlignHCenter
            verticalAlignment: Text.AlignVCenter
            color: (memWarning || memCritical) ? root.memColor : root.textColor
            Layout.row: isVertical ? 0 : 0
            Layout.column: isVertical ? 0 : 1
          }

          // Compact mode
          Loader {
            active: compactMode
            visible: compactMode
            sourceComponent: miniGaugeComponent
            Layout.alignment: Qt.AlignCenter
            Layout.row: 0
            Layout.column: 1

            onLoaded: {
              item.ratio = Qt.binding(() => root.memPercent / 100);
              item.fillColor = Qt.binding(() => root.memColor);
            }
          }
        }
      }

      // Swap Usage Component
      Item {
        id: swapContainer
        implicitWidth: swapContent.implicitWidth
        implicitHeight: swapContent.implicitHeight
        Layout.preferredWidth: isVertical ? root.width : implicitWidth
        Layout.preferredHeight: compactMode ? implicitHeight : capsuleHeight
        Layout.alignment: isVertical ? Qt.AlignHCenter : Qt.AlignVCenter
        visible: showSwapUsage && root.swapTotalGb > 0

        GridLayout {
          id: swapContent
          anchors.centerIn: parent
          flow: (isVertical && !compactMode) ? GridLayout.TopToBottom : GridLayout.LeftToRight
          rows: (isVertical && !compactMode) ? 2 : 1
          columns: (isVertical && !compactMode) ? 1 : 2
          rowSpacing: Style.marginXXS
          columnSpacing: Style.marginXS

          Item {
            Layout.preferredWidth: iconSize
            Layout.preferredHeight: (compactMode || isVertical) ? iconSize : capsuleHeight
            Layout.alignment: Qt.AlignCenter
            Layout.row: (isVertical && !compactMode) ? 1 : 0
            Layout.column: 0

            NIcon {
              icon: "exchange"
              pointSize: iconSize
              applyUiScale: false
              x: Style.pixelAlignCenter(parent.width, width)
              y: Style.pixelAlignCenter(parent.height, contentHeight)
              color: (swapWarning || swapCritical) ? root.swapColor : root.iconColor
            }
          }

          // Text mode
          NText {
            visible: !compactMode
            text: SysStatUi.formatRamDisplay(root.sysstat, {
                                                       swap: true,
                                                       percent: true,
                                                       padding: usePadding
                                                     })
            family: fontFamily
            pointSize: barFontSize
            applyUiScale: false
            Layout.alignment: Qt.AlignCenter
            horizontalAlignment: Text.AlignHCenter
            verticalAlignment: Text.AlignVCenter
            color: (swapWarning || swapCritical) ? root.swapColor : root.textColor
            Layout.row: isVertical ? 0 : 0
            Layout.column: isVertical ? 0 : 1
          }

          // Compact mode
          Loader {
            active: compactMode
            visible: compactMode
            sourceComponent: miniGaugeComponent
            Layout.alignment: Qt.AlignCenter
            Layout.row: 0
            Layout.column: 1

            onLoaded: {
              item.ratio = Qt.binding(() => root.swapPercent / 100);
              item.fillColor = Qt.binding(() => root.swapColor);
            }
          }
        }
      }

      // Network Download Speed Component
      Item {
        implicitWidth: downloadContent.implicitWidth
        implicitHeight: downloadContent.implicitHeight
        Layout.preferredWidth: isVertical ? root.width : implicitWidth
        Layout.preferredHeight: compactMode ? implicitHeight : capsuleHeight
        Layout.alignment: isVertical ? Qt.AlignHCenter : Qt.AlignVCenter
        visible: showNetworkStats

        GridLayout {
          id: downloadContent
          anchors.centerIn: parent
          flow: (isVertical && !compactMode) ? GridLayout.TopToBottom : GridLayout.LeftToRight
          rows: (isVertical && !compactMode) ? 2 : 1
          columns: (isVertical && !compactMode) ? 1 : 2
          rowSpacing: Style.marginXXS
          columnSpacing: Style.marginXS

          Item {
            Layout.preferredWidth: iconSize
            Layout.preferredHeight: (compactMode || isVertical) ? iconSize : capsuleHeight
            Layout.alignment: Qt.AlignCenter
            Layout.row: (isVertical && !compactMode) ? 1 : 0
            Layout.column: 0

            NIcon {
              icon: "download-speed"
              pointSize: iconSize
              applyUiScale: false
              x: Style.pixelAlignCenter(parent.width, width)
              y: Style.pixelAlignCenter(parent.height, contentHeight)
              color: root.iconColor
            }
          }

          // Text mode
          NText {
            visible: !compactMode
            text: isVertical ? SysStatUi.formatCompactSpeed(root.rxSpeed) : SysStatUi.formatSpeed(root.rxSpeed).padStart(paddingSpeed, " ")
            family: fontFamily
            pointSize: barFontSize
            applyUiScale: false
            Layout.alignment: Qt.AlignCenter
            horizontalAlignment: Text.AlignHCenter
            verticalAlignment: Text.AlignVCenter
            color: root.textColor
            Layout.row: isVertical ? 0 : 0
            Layout.column: isVertical ? 0 : 1
          }

          // Compact mode
          Loader {
            active: compactMode
            visible: compactMode
            sourceComponent: miniGaugeComponent
            Layout.alignment: Qt.AlignCenter
            Layout.row: 0
            Layout.column: 1

            onLoaded: {
              item.ratio = Qt.binding(() => root.rxRatio);
            }
          }
        }
      }

      // Network Upload Speed Component
      Item {
        implicitWidth: uploadContent.implicitWidth
        implicitHeight: uploadContent.implicitHeight
        Layout.preferredWidth: isVertical ? root.width : implicitWidth
        Layout.preferredHeight: compactMode ? implicitHeight : capsuleHeight
        Layout.alignment: isVertical ? Qt.AlignHCenter : Qt.AlignVCenter
        visible: showNetworkStats

        GridLayout {
          id: uploadContent
          anchors.centerIn: parent
          flow: (isVertical && !compactMode) ? GridLayout.TopToBottom : GridLayout.LeftToRight
          rows: (isVertical && !compactMode) ? 2 : 1
          columns: (isVertical && !compactMode) ? 1 : 2
          rowSpacing: Style.marginXXS
          columnSpacing: Style.marginXS

          Item {
            Layout.preferredWidth: iconSize
            Layout.preferredHeight: (compactMode || isVertical) ? iconSize : capsuleHeight
            Layout.alignment: Qt.AlignCenter
            Layout.row: (isVertical && !compactMode) ? 1 : 0
            Layout.column: 0

            NIcon {
              icon: "upload-speed"
              pointSize: iconSize
              applyUiScale: false
              x: Style.pixelAlignCenter(parent.width, width)
              y: Style.pixelAlignCenter(parent.height, contentHeight)
              color: root.iconColor
            }
          }

          // Text mode
          NText {
            visible: !compactMode
            text: isVertical ? SysStatUi.formatCompactSpeed(root.txSpeed) : SysStatUi.formatSpeed(root.txSpeed).padStart(paddingSpeed, " ")
            family: fontFamily
            pointSize: barFontSize
            applyUiScale: false
            Layout.alignment: Qt.AlignCenter
            horizontalAlignment: Text.AlignHCenter
            verticalAlignment: Text.AlignVCenter
            color: root.textColor
            Layout.row: isVertical ? 0 : 0
            Layout.column: isVertical ? 0 : 1
          }

          // Compact mode
          Loader {
            active: compactMode
            visible: compactMode
            sourceComponent: miniGaugeComponent
            Layout.alignment: Qt.AlignCenter
            Layout.row: 0
            Layout.column: 1

            onLoaded: {
              item.ratio = Qt.binding(() => root.txRatio);
            }
          }
        }
      }

      // Disk Usage Component (primary drive)
      Item {
        id: diskContainer
        implicitWidth: diskContent.implicitWidth
        implicitHeight: diskContent.implicitHeight
        Layout.preferredWidth: isVertical ? root.width : implicitWidth
        Layout.preferredHeight: compactMode ? implicitHeight : capsuleHeight
        Layout.alignment: isVertical ? Qt.AlignHCenter : Qt.AlignVCenter
        visible: showDiskUsage

        GridLayout {
          id: diskContent
          anchors.centerIn: parent
          flow: (isVertical && !compactMode) ? GridLayout.TopToBottom : GridLayout.LeftToRight
          rows: (isVertical && !compactMode) ? 2 : 1
          columns: (isVertical && !compactMode) ? 1 : 2
          rowSpacing: Style.marginXXS
          columnSpacing: Style.marginXS

          Item {
            Layout.preferredWidth: iconSize
            Layout.preferredHeight: (compactMode || isVertical) ? iconSize : capsuleHeight
            Layout.alignment: Qt.AlignCenter
            Layout.row: (isVertical && !compactMode) ? 1 : 0
            Layout.column: 0

            NIcon {
              icon: "storage"
              pointSize: iconSize
              applyUiScale: false
              x: Style.pixelAlignCenter(parent.width, width)
              y: Style.pixelAlignCenter(parent.height, contentHeight)
              color: (diskWarning || diskCritical) ? SysStatUi.diskColor(root.sysstat, diskPath) : root.iconColor
            }
          }

          // Text mode
          NText {
            visible: !compactMode
            text: SysStatUi.formatDiskDisplay(root.sysstat, diskPath, {
                                                        percent: showDiskUsageAsPercent,
                                                        available: showDiskAvailable,
                                                        padding: usePadding
                                                      })
            family: fontFamily
            pointSize: barFontSize
            applyUiScale: false
            Layout.alignment: Qt.AlignCenter
            horizontalAlignment: Text.AlignHCenter
            verticalAlignment: Text.AlignVCenter
            color: (diskWarning || diskCritical) ? SysStatUi.diskColor(root.sysstat, diskPath) : root.textColor
            Layout.row: isVertical ? 0 : 0
            Layout.column: isVertical ? 0 : 1
          }

          // Compact mode
          Loader {
            active: compactMode
            visible: compactMode
            sourceComponent: miniGaugeComponent
            Layout.alignment: Qt.AlignCenter
            Layout.row: 0
            Layout.column: 1

            onLoaded: {
              item.ratio = Qt.binding(() => (showDiskAvailable ? root.diskAvailPercents[diskPath] : root.diskPercents[diskPath] ?? 0) / 100);
              item.fillColor = Qt.binding(() => SysStatUi.diskColor(root.sysstat, diskPath, showDiskAvailable));
            }
          }
        }
      }
    }
  }

  // MouseArea at root level for extended click area
  MouseArea {
    id: tooltipArea
    enabled: !root.fashionMode
    anchors.fill: parent
    cursorShape: Qt.PointingHandCursor
    acceptedButtons: Qt.LeftButton | Qt.RightButton | Qt.MiddleButton
    hoverEnabled: true
    onClicked: mouse => {
      if (mouse.button === Qt.LeftButton) {
        PanelService.getPanel("systemStatsPanel", screen)?.toggle(root);
        TooltipService.hide();
      } else if (mouse.button === Qt.RightButton) {
        TooltipService.hide();
        PanelService.showContextMenu(contextMenu, root, screen);
      } else if (mouse.button === Qt.MiddleButton) {
        TooltipService.hide();
        openExternalMonitor();
      }
    }
    onEntered: {
      if (!PanelService.getPanel("systemStatsPanel", screen).isPanelOpen) {
        TooltipService.show(root, buildTooltipContent(), BarService.getTooltipDirection(root.screen?.name, root.section === "dock"));
        tooltipRefreshTimer.start();
      }
    }
    onExited: {
      tooltipRefreshTimer.stop();
      TooltipService.hide();
    }
  }

  Timer {
    id: tooltipRefreshTimer
    interval: 1000
    repeat: true
    onTriggered: {
      if (tooltipArea.containsMouse) {
        TooltipService.updateText(buildTooltipContent());
      }
    }
  }

  // Fashion dock: the stat grid collapses to a tile; clicks mirror the bar
  // widget's bindings (panel toggle, external monitor, widget menu).
  FashionTile {
    anchors.centerIn: parent
    visible: root.fashionMode
    icon: "cpu-usage"
    tooltipText: root.buildTooltipContent()
    tooltipDirection: BarService.getTooltipDirection(root.screen?.name, root.section === "dock")
    onClicked: {
      TooltipService.hide(root);
      PanelService.getPanel("systemStatsPanel", root.screen)?.toggle(root);
    }
    onMiddleClicked: root.openExternalMonitor()
    onRightClicked: {
      TooltipService.hide(root);
      PanelService.showContextMenu(contextMenu, root, root.screen);
    }
  }
}

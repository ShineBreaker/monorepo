import Nosd.Core 1.0
import QtQuick
import QtQuick.Layouts
import QtQuick.Window
import Quickshell
import qs.Commons
import qs.Modules.DesktopWidgets
import qs.Services.System
import qs.Services.UI
import qs.Widgets

DraggableDesktopWidget {
  id: root

  // Widget settings
  readonly property var widgetMetadata: DesktopWidgetRegistry.widgetMetadata["SystemStat"]
  readonly property string statType: (widgetData && widgetData.statType !== undefined) ? widgetData.statType : (widgetMetadata.statType !== undefined ? widgetMetadata.statType : "CPU")
  readonly property string diskPath: (widgetData && widgetData.diskPath !== undefined) ? widgetData.diskPath : "/"
  readonly property string layout: (widgetData && widgetData.layout !== undefined) ? widgetData.layout : (widgetMetadata.layout !== undefined ? widgetMetadata.layout : "side")

  readonly property var sysstat: NosdCore.topic("sysstat").data
  readonly property bool effectivelyVisible: root.visible && Window.window && Window.window.visible

  readonly property var statTopics: {
    switch (root.statType) {
    case "CPU":
      return ["sysstat", "sysstat.cpu_history", "sysstat.cpu_temp_history"];
    case "GPU":
      return ["sysstat", "sysstat.gpu_history"];
    case "Memory":
      return ["sysstat", "sysstat.mem_history"];
    case "Disk":
      return ["sysstat", "sysstat.disk_history:" + root.diskPath];
    case "Network":
      return ["sysstat", "sysstat.net_rx_history", "sysstat.net_tx_history"];
    default:
      return ["sysstat"];
    }
  }

  NosdSubscription {
    topics: root.statTopics
    active: root.effectivelyVisible
  }

  // Fixed colors
  readonly property color color: Colors.mPrimary
  readonly property color color2: Colors.mSecondary

  // Legend items model - each item has: text, color, icon (optional), bold (optional), opacity (optional), elide (optional)
  readonly property var legendItems: {
    const data = root.sysstat;
    switch (root.statType) {
    case "CPU":
      return [
            {
              icon: "cpu-usage",
              text: Math.round(data.cpuUsage || 0) + "%",
              color: root.color
            },
            {
              icon: "cpu-usage",
              text: data.cpuFreq || "0.0GHz",
              color: root.color,
              opacity: 0.8
            },
            {
              icon: "cpu-temperature",
              text: (data.cpuTemp || 0) + "°C",
              color: root.color2
            }
          ];
    case "GPU":
      return [
            {
              icon: "gpu-temperature",
              text: Math.round(data.gpuTemp || 0) + "°C",
              color: root.color
            }
          ];
    case "Memory":
      return [
            {
              icon: "memory",
              text: Math.round(data.memPercent || 0) + "%",
              color: root.color
            }
          ];
    case "Disk":
      var percents = data.diskPercents || ({});
      var items = [
            {
              icon: "storage",
              text: Math.round(percents[root.diskPath] || 0) + "%",
              color: root.color
            }
          ];
      if (root.diskPath !== "/") {
        items.push({
                     text: root.diskPath,
                     color: root.color,
                     opacity: 0.8,
                     elide: true
                   });
      }
      return items;
    case "Network":
      return [
            {
              icon: "download-speed",
              text: SysStatUi.formatSpeed(data.rxSpeed || 0),
              color: root.color
            },
            {
              icon: "upload-speed",
              text: SysStatUi.formatSpeed(data.txSpeed || 0),
              color: root.color2
            }
          ];
    default:
      return [];
    }
  }

  // 历史曲线直接消费 daemon 的 sysstat.*_history ring series
  readonly property NosdRingSeries series: {
    switch (root.statType) {
    case "CPU":
      return NosdCore.ringSeries("sysstat.cpu_history");
    case "GPU":
      return NosdCore.ringSeries("sysstat.gpu_history");
    case "Memory":
      return NosdCore.ringSeries("sysstat.mem_history");
    case "Disk":
      return NosdCore.ringSeries("sysstat.disk_history:" + root.diskPath);
    case "Network":
      return NosdCore.ringSeries("sysstat.net_rx_history");
    default:
      return null;
    }
  }
  readonly property NosdRingSeries series2: {
    switch (root.statType) {
    case "CPU":
      return NosdCore.ringSeries("sysstat.cpu_temp_history");
    case "Network":
      return NosdCore.ringSeries("sysstat.net_tx_history");
    default:
      return null;
    }
  }
  readonly property NosdRingSeries gpuSeries: NosdCore.ringSeries("sysstat.gpu_history")
  readonly property NosdRingSeries cpuTempSeries: NosdCore.ringSeries("sysstat.cpu_temp_history")
  readonly property NosdRingSeries rxSeries: NosdCore.ringSeries("sysstat.net_rx_history")
  readonly property NosdRingSeries txSeries: NosdCore.ringSeries("sysstat.net_tx_history")

  // 与旧 service 一致的自适应上限：空历史时保留最小量程
  readonly property real rxMaxSpeed: Math.max(root.rxSeries.count > 0 ? root.rxSeries.max : 0, 1000000)
  readonly property real txMaxSpeed: Math.max(root.txSeries.count > 0 ? root.txSeries.max : 0, 512000)

  // Graph min/max values
  readonly property real graphMinValue: root.statType === "GPU" ? Math.max((root.gpuSeries.count > 0 ? Math.min(30, root.gpuSeries.min) : 30) - 5, 0) : 0
  readonly property real graphMaxValue: {
    switch (root.statType) {
    case "CPU":
    case "Memory":
    case "Disk":
      return 100;
    case "GPU":
      return Math.max((root.gpuSeries.count > 0 ? Math.max(80, root.gpuSeries.max) : 80) + 5, 1);
    case "Network":
      return root.rxMaxSpeed;
    default:
      return 100;
    }
  }
  readonly property real graphMinValue2: {
    switch (root.statType) {
    case "CPU":
      return Math.max((root.cpuTempSeries.count > 0 ? Math.min(30, root.cpuTempSeries.min) : 30) - 5, 0);
    default:
      return graphMinValue;
    }
  }
  readonly property real graphMaxValue2: {
    switch (root.statType) {
    case "CPU":
      return Math.max((root.cpuTempSeries.count > 0 ? Math.max(80, root.cpuTempSeries.max) : 80) + 5, 1);
    case "Network":
      return root.txMaxSpeed;
    default:
      return graphMaxValue;
    }
  }

  implicitWidth: Math.round(240 * widgetScale)
  implicitHeight: Math.round(120 * widgetScale)
  width: implicitWidth
  height: implicitHeight

  // Update interval per stat type
  readonly property int graphUpdateInterval: {
    switch (root.statType) {
    case "CPU":
      return SysStatUi.cpuUsageIntervalMs;
    case "GPU":
      return SysStatUi.gpuIntervalMs;
    case "Memory":
      return SysStatUi.memIntervalMs;
    case "Disk":
      return SysStatUi.diskIntervalMs;
    case "Network":
      return SysStatUi.networkIntervalMs;
    default:
      return 1000;
    }
  }

  // Graph component (shared between layouts)
  Component {
    id: graphComponent
    NGraph {
      series: root.series
      series2: root.series2
      minValue: root.graphMinValue
      maxValue: root.graphMaxValue
      minValue2: root.graphMinValue2
      maxValue2: root.graphMaxValue2
      color: root.color
      color2: root.color2
      fill: true
      updateInterval: root.graphUpdateInterval
      strokeWidth: Math.max(1, root.widgetScale)
      animateScale: root.statType === "Network"
    }
  }

  // Side layout: icon + legend on left, graph on right
  // Content clip matching the card's rounded corners; the base draws the background.
  Rectangle {
    id: statMask
    anchors.fill: parent
    color: "transparent"
    radius: root.roundedCorners ? Math.min(Math.round(Style.radiusWindow * root.widgetScale), Style.radiusWindow, width / 2, height / 2) : 0
    clip: true
    RowLayout {
      anchors.fill: parent
      anchors.margins: root.showBackground ? Math.round(Style.marginM * widgetScale) : 0
      spacing: Math.round(Style.marginL * widgetScale)
      visible: root.layout === "side"

      ColumnLayout {
        Layout.alignment: Qt.AlignVCenter
        Layout.fillHeight: true
        Layout.preferredWidth: Math.round(64 * widgetScale)
        spacing: Style.marginXS * root.widgetScale

        Repeater {
          model: root.legendItems
          delegate: RowLayout {
            Layout.alignment: Qt.AlignHCenter
            spacing: Math.round(Style.marginXXS * root.widgetScale)

            NIcon {
              visible: !!modelData.icon
              icon: modelData.icon || ""
              color: modelData.color
              pointSize: Style.fontSizeS * root.widgetScale
              opacity: modelData.opacity !== undefined ? modelData.opacity : 1.0
            }

            NText {
              text: modelData.text
              color: modelData.color
              pointSize: Style.fontSizeS * root.widgetScale
              numeric: true
              font.weight: modelData.bold ? Style.fontWeightSemiBold : Style.fontWeightRegular
              opacity: modelData.opacity !== undefined ? modelData.opacity : 1.0
              elide: modelData.elide ? Text.ElideMiddle : Text.ElideNone
              Layout.maximumWidth: modelData.elide ? Math.round(56 * root.widgetScale) : -1
              horizontalAlignment: Text.AlignHCenter
            }
          }
        }
      }

      Loader {
        active: root.layout === "side"
        Layout.fillWidth: true
        Layout.fillHeight: true
        sourceComponent: graphComponent
      }
    }

    // Bottom layout: full-width graph, horizontal legend at bottom
    ColumnLayout {
      anchors.fill: parent
      anchors.margins: root.showBackground ? Math.round(Style.marginM * widgetScale) : 0
      spacing: Math.round(Style.marginS * widgetScale)
      visible: root.layout === "bottom"

      Loader {
        active: root.layout === "bottom"
        Layout.fillWidth: true
        Layout.fillHeight: true
        sourceComponent: graphComponent
      }

      RowLayout {
        Layout.fillWidth: true
        Layout.alignment: Qt.AlignHCenter
        spacing: Math.round(Style.marginM * widgetScale)

        Repeater {
          model: root.legendItems
          delegate: RowLayout {
            Layout.alignment: Qt.AlignVCenter
            spacing: Math.round(Style.marginXXS * root.widgetScale)

            NIcon {
              Layout.alignment: Qt.AlignVCenter
              visible: !!modelData.icon
              icon: modelData.icon || ""
              color: modelData.color
              pointSize: Style.fontSizeS * root.widgetScale
              opacity: modelData.opacity !== undefined ? modelData.opacity : 1.0
            }

            NText {
              Layout.alignment: Qt.AlignVCenter
              text: modelData.text
              color: modelData.color
              pointSize: Style.fontSizeS * root.widgetScale
              numeric: true
              font.weight: modelData.bold ? Style.fontWeightSemiBold : Style.fontWeightRegular
              opacity: modelData.opacity !== undefined ? modelData.opacity : 1.0
              elide: modelData.elide ? Text.ElideMiddle : Text.ElideNone
              Layout.maximumWidth: modelData.elide ? Math.round(56 * root.widgetScale) : -1
            }
          }
        }
      }
    }
  }
}

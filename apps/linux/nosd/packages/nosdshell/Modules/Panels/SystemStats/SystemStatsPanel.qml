import Nosd.Core 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import qs.Commons
import qs.Modules.MainScreen
import qs.Services.System
import qs.Services.UI
import qs.Widgets

SmartPanel {
  id: root

  dimsBackground: false

  // 面板真正可见（isPanelVisible）时才订阅 sysstat，关闭/hide 即释放订阅；
  // 每个实例独立声明，多个屏幕不再共享固定 key。
  readonly property var sysstat: NosdCore.topic("sysstat").data
  readonly property real cpuUsage: root.sysstat.cpuUsage || 0
  readonly property string cpuFreq: root.sysstat.cpuFreq || "0.0GHz"
  readonly property real cpuTemp: root.sysstat.cpuTemp || 0
  readonly property real memPercent: root.sysstat.memPercent || 0
  readonly property real memGb: root.sysstat.memGb || 0
  readonly property real swapGb: root.sysstat.swapGb || 0
  readonly property real swapTotalGb: root.sysstat.swapTotalGb || 0
  readonly property real gpuTemp: root.sysstat.gpuTemp || 0
  readonly property bool gpuAvailable: root.sysstat.gpuAvailable === true
  readonly property real loadAvg1: root.sysstat.loadAvg1 || 0
  readonly property real loadAvg5: root.sysstat.loadAvg5 || 0
  readonly property real loadAvg15: root.sysstat.loadAvg15 || 0
  readonly property int nproc: root.sysstat.nproc || 0
  readonly property real rxSpeed: root.sysstat.rxSpeed || 0
  readonly property real txSpeed: root.sysstat.txSpeed || 0
  readonly property var diskPercents: root.sysstat.diskPercents || ({})
  readonly property var diskUsedGb: root.sysstat.diskUsedGb || ({})
  readonly property var diskSizeGb: root.sysstat.diskSizeGb || ({})
  readonly property NosdRingSeries rxSeries: NosdCore.ringSeries("sysstat.net_rx_history")
  readonly property NosdRingSeries txSeries: NosdCore.ringSeries("sysstat.net_tx_history")
  readonly property real rxMaxSpeed: Math.max(root.rxSeries.count > 0 ? root.rxSeries.max : 0, 1000000)
  readonly property real txMaxSpeed: Math.max(root.txSeries.count > 0 ? root.txSeries.max : 0, 512000)

  NosdSubscription {
    topics: ["sysstat", "sysstat.net_rx_history", "sysstat.net_tx_history"]
    active: root.isPanelVisible
  }

  preferredWidth: Math.round(300 * Style.uiScaleRatio)

  panelContent: Item {
    id: panelContent
    property real contentPreferredHeight: Math.min(mainColumn.implicitHeight + Style.margin2M, (root.screen?.height ?? 1080) * 0.7)

    // Get diskPath from bar's SystemMonitor widget if available, otherwise use "/"
    readonly property string diskPath: {
      const sysMonWidget = BarService.lookupWidget("SystemMonitor");
      if (sysMonWidget && sysMonWidget.diskPath) {
        return sysMonWidget.diskPath;
      }
      return "/";
    }

    NScrollView {
      id: scrollView
      anchors.fill: parent
      horizontalPolicy: ScrollBar.AlwaysOff
      verticalPolicy: ScrollBar.AsNeeded
      reserveScrollbarSpace: false

      ColumnLayout {
        id: mainColumn
        width: scrollView.availableWidth
        spacing: Style.marginXS

        NPanelSection {
          text: I18n.tr("system-monitor.title")
          Layout.fillWidth: true
          Layout.topMargin: Style.marginM
        }

        StatRow {
          label: I18n.tr("system-monitor.cpu-usage")
          value: `${Math.round(root.cpuUsage)}% (${root.cpuFreq.replace(/[^0-9.]/g, "")} GHz)`
          gaugeRatio: root.cpuUsage / 100
        }

        StatRow {
          label: I18n.tr("system-monitor.cpu-temp")
          value: `${Math.round(root.cpuTemp)}°C`
          gaugeRatio: Math.min(root.cpuTemp / 100, 1)
          visible: root.cpuTemp > 0
        }

        StatRow {
          label: I18n.tr("common.memory")
          value: `${Math.round(root.memPercent)}% (${root.memGb.toFixed(1)} GiB)`
          gaugeRatio: root.memPercent / 100
        }

        StatRow {
          label: I18n.tr("bar.system-monitor.swap-usage-label")
          value: `${root.swapGb.toFixed(1)} / ${root.swapTotalGb.toFixed(1)} GiB`
          gaugeRatio: root.swapTotalGb > 0 ? root.swapGb / root.swapTotalGb : 0
          visible: root.swapTotalGb > 0
        }

        StatRow {
          label: I18n.tr("system-monitor.gpu-temp")
          value: `${Math.round(root.gpuTemp)}°C`
          visible: root.gpuAvailable
        }

        StatRow {
          label: I18n.tr("system-monitor.load-average")
          value: `${root.loadAvg1.toFixed(2)} • ${root.loadAvg5.toFixed(2)} • ${root.loadAvg15.toFixed(2)}`
          visible: root.nproc > 0
        }

        StatRow {
          label: I18n.tr("system-monitor.disk")
          value: {
            const usedGb = root.diskUsedGb[panelContent.diskPath] || 0;
            const sizeGb = root.diskSizeGb[panelContent.diskPath] || 0;
            const percent = root.diskPercents[panelContent.diskPath] || 0;
            return `${percent}% (${usedGb.toFixed(1)} / ${sizeGb.toFixed(1)} GB)`;
          }
          gaugeRatio: (root.diskPercents[panelContent.diskPath] || 0) / 100
        }

        NPanelSection {
          text: I18n.tr("common.network")
          Layout.fillWidth: true
        }

        StatRow {
          label: I18n.tr("system-monitor.rx")
          value: SysStatUi.formatSpeed(root.rxSpeed).replace(/([0-9.]+)([A-Za-z]+)/, "$1 $2") + "/s"
          gaugeRatio: root.rxMaxSpeed > 0 ? root.rxSpeed / root.rxMaxSpeed : 0
        }

        StatRow {
          label: I18n.tr("system-monitor.tx")
          value: SysStatUi.formatSpeed(root.txSpeed).replace(/([0-9.]+)([A-Za-z]+)/, "$1 $2") + "/s"
          gaugeRatio: root.txMaxSpeed > 0 ? root.txSpeed / root.txMaxSpeed : 0
        }

        Item {
          Layout.preferredHeight: Style.marginS
        }
      }
    }
  }

  component StatRow: ColumnLayout {
    id: statRow

    property string label: ""
    property string value: ""
    property real gaugeRatio: -1 // < 0 hides the gauge
    property color gaugeColor: Colors.accent

    spacing: Style.marginXXS
    Layout.fillWidth: true

    Item {
      Layout.fillWidth: true
      Layout.preferredHeight: Style.quickPanelCompactRowHeight

      RowLayout {
        anchors.fill: parent
        anchors.leftMargin: Style.marginM
        anchors.rightMargin: Style.marginM
        spacing: Style.marginM

        NText {
          Layout.fillWidth: true
          text: statRow.label
          pointSize: Style.fontSizeM
          elide: Text.ElideRight
        }

        NText {
          text: statRow.value
          pointSize: Style.fontSizeS
          color: Colors.onShellSecondary
          numeric: true
        }
      }
    }

    NLinearGauge {
      visible: statRow.gaugeRatio >= 0
      Layout.fillWidth: true
      Layout.leftMargin: Style.marginM
      Layout.rightMargin: Style.marginM
      Layout.preferredHeight: Style.progressTrackHeight
      orientation: Qt.Horizontal
      ratio: Math.max(0, Math.min(1, statRow.gaugeRatio))
      fillColor: statRow.gaugeColor
    }
  }
}

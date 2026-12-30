import Nosd.Core 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Window
import qs.Commons
import qs.Services.System
import qs.Widgets

ColumnLayout {
  id: root
  spacing: Style.marginM
  width: Style.settingsWidgetContentWidth

  readonly property var sysstat: NosdCore.topic("sysstat").data
  readonly property bool effectivelyVisible: root.visible && Window.window && Window.window.visible

  NosdSubscription {
    topics: ["sysstat"]
    active: root.effectivelyVisible
  }

  property var widgetData: null
  property var widgetMetadata: null

  signal settingsChanged(var settings)

  WidgetSettingsHelper {
    id: settingsHelper
    widgetData: root.widgetData
    widgetMetadata: root.widgetMetadata
  }

  property string valueStatType: settingsHelper.value("statType")
  property string valueDiskPath: settingsHelper.value("diskPath")
  property bool valueShowBackground: settingsHelper.value("showBackground")
  property bool valueRoundedCorners: settingsHelper.value("roundedCorners")
  property string valueLayout: settingsHelper.value("layout")

  function saveSettings() {
    var settings = settingsHelper.save();
    settingsChanged(settings);
    return settings;
  }

  NComboBox {
    Layout.fillWidth: true
    label: I18n.tr("panels.desktop-widgets.system-stat-stat-type-label")
    currentKey: valueStatType
    minimumWidth: 260 * Style.uiScaleRatio
    model: {
      let items = [
            {
              "key": "CPU",
              "name": I18n.tr("system-monitor.cpu-usage")
            },
            {
              "key": "Memory",
              "name": I18n.tr("common.memory")
            },
            {
              "key": "Network",
              "name": I18n.tr("bar.system-monitor.network-traffic-label")
            },
            {
              "key": "Disk",
              "name": I18n.tr("system-monitor.disk")
            }
          ];
      if (Settings.data.systemMonitor.enableDgpuMonitoring)
        items.push({
                     "key": "GPU",
                     "name": I18n.tr("panels.system-monitor.gpu-section-label")
                   });
      return items;
    }
    onSelected: key => {
      settingsHelper.set("statType", key);
      saveSettings();
    }
    defaultValue: widgetMetadata.statType
  }

  NComboBox {
    Layout.fillWidth: true
    visible: valueStatType === "Disk"
    label: I18n.tr("bar.system-monitor.disk-path-label")
    model: {
      const paths = Object.keys(root.sysstat.diskPercents || ({})).sort();
      return paths.map(path => ({
        key: path,
        name: path
      }));
    }
      currentKey: valueDiskPath
      onSelected: key => {
      settingsHelper.set("diskPath", key);
      saveSettings();
    }
      defaultValue: widgetMetadata.diskPath
    }

      NDivider {
      Layout.fillWidth: true
    }

      NToggle {
      Layout.fillWidth: true
      label: I18n.tr("panels.desktop-widgets.system-stat-show-background-label")
      checked: valueShowBackground
      onToggled: checked => {
      settingsHelper.set("showBackground", checked);
      saveSettings();
    }
      defaultValue: widgetMetadata.showBackground
    }

      NToggle {
      Layout.fillWidth: true
      visible: valueShowBackground
      label: I18n.tr("panels.desktop-widgets.system-stat-rounded-corners-label")
      checked: valueRoundedCorners
      onToggled: checked => {
      settingsHelper.set("roundedCorners", checked);
      saveSettings();
    }
      defaultValue: widgetMetadata.roundedCorners
    }

      NDivider {
      Layout.fillWidth: true
    }

      NComboBox {
      Layout.fillWidth: true
      label: I18n.tr("panels.desktop-widgets.system-stat-layout-label")
      currentKey: valueLayout
      minimumWidth: 260 * Style.uiScaleRatio
      model: [
      {
      "key": "side",
      "name": I18n.tr("panels.desktop-widgets.system-stat-layout-side")
    },
      {
      "key": "bottom",
      "name": I18n.tr("panels.desktop-widgets.system-stat-layout-bottom")
    }
      ]
      onSelected: key => {
      settingsHelper.set("layout", key);
      saveSettings();
    }
      defaultValue: widgetMetadata.layout
    }
    }

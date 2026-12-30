import Nosd.Core 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import qs.Commons
import qs.Modules.MainScreen
import qs.Services.Compositor
import qs.Services.Hardware
import qs.Services.UI
import qs.Widgets

SmartPanel {
  id: root

  dimsBackground: false

  preferredWidth: Math.round(260 * Style.uiScaleRatio)

  panelContent: Item {
    id: panelContent
    property real contentPreferredHeight: Math.min(mainColumn.implicitHeight + Style.margin2M, (root.screen?.height ?? 1080) * 0.7)

    property var brightnessWidgetInstance: BarService.lookupWidget("Brightness", screen ? screen.name : null)
    readonly property var brightnessWidgetSettings: brightnessWidgetInstance ? brightnessWidgetInstance.widgetSettings : null
    readonly property var brightnessWidgetMetadata: BarWidgetRegistry.widgetMetadata["Brightness"]

    function resolveWidgetSetting(key, defaultValue) {
      if (brightnessWidgetSettings && brightnessWidgetSettings[key] !== undefined)
        return brightnessWidgetSettings[key];
      if (brightnessWidgetMetadata && brightnessWidgetMetadata[key] !== undefined)
        return brightnessWidgetMetadata[key];
      return defaultValue;
    }

    Connections {
      target: BarService
      function onActiveWidgetsChanged() {
        panelContent.brightnessWidgetInstance = BarService.lookupWidget("Brightness", screen ? screen.name : null);
      }
    }

    readonly property var brightnessState: NosdCore.topic("hardware.brightness").data
    readonly property int brightnessRev: NosdCore.topic("hardware.brightness").rev
    readonly property var brightnessTargets: {
      const rev = panelContent.brightnessRev;
      if (rev < 0)
        return [];
      return HardwareUi.brightnessTargets(NosdCore.listModel("hardware.brightness"), panelContent.brightnessState, Settings.data.brightness.enableDdcSupport);
    }

    property real globalBrightness: 0
    property bool globalBrightnessChanging: false
    property int globalBrightnessCapableMonitors: 0

    function updateGlobalBrightness() {
      const targets = panelContent.brightnessTargets;
      panelContent.globalBrightnessCapableMonitors = targets.length;
      if (panelContent.globalBrightnessChanging)
        return;
      if (targets.length === 0) {
        panelContent.globalBrightness = 0;
        return;
      }
      let total = 0;
      for (let i = 0; i < targets.length; i++)
        total += isNaN(targets[i].brightness) ? 0 : Number(targets[i].brightness);
      panelContent.globalBrightness = total / targets.length;
    }

    function applyGlobalBrightness(value) {
      const targets = panelContent.brightnessTargets;
      for (let i = 0; i < targets.length; i++) {
        NosdCore.call("hardware.set_brightness", {
          "value": value,
          "device": targets[i].device
        });
      }
    }

    onBrightnessTargetsChanged: panelContent.updateGlobalBrightness()
    Component.onCompleted: panelContent.updateGlobalBrightness()

    Connections {
      target: NosdCore.topic("hardware.brightness")
      function onRevChanged() {
        Qt.callLater(() => panelContent.updateGlobalBrightness());
      }
    }

    NScrollView {
      id: brightnessScrollView
      anchors.fill: parent
      horizontalPolicy: ScrollBar.AlwaysOff
      verticalPolicy: ScrollBar.AsNeeded
      reserveScrollbarSpace: false

      ColumnLayout {
        id: mainColumn
        spacing: Style.marginS
        width: brightnessScrollView.availableWidth

        // ---- Global brightness (when the widget applies to all monitors) ----
        NPanelSection {
          Layout.fillWidth: true
          Layout.topMargin: Style.marginM
          text: I18n.tr("panels.display.monitors-global-brightness-label")
          visible: panelContent.globalBrightnessCapableMonitors > 1 && panelContent.resolveWidgetSetting("applyToAllMonitors", false)
        }

        Item {
          Layout.fillWidth: true
          Layout.preferredHeight: Style.quickPanelRowHeight
          visible: panelContent.globalBrightnessCapableMonitors > 1 && panelContent.resolveWidgetSetting("applyToAllMonitors", false)

          RowLayout {
            anchors.fill: parent
            anchors.leftMargin: Style.marginM
            anchors.rightMargin: Style.marginM
            spacing: Style.marginS

            NIcon {
              icon: HardwareUi.brightnessIcon(panelContent.globalBrightness)
              pointSize: Style.fontSizeXL
              color: Colors.onShell
            }

            NValueSlider {
              id: globalBrightnessSlider
              from: 0
              to: 1
              value: panelContent.globalBrightness
              stepSize: 0.01
              enabled: panelContent.globalBrightnessCapableMonitors > 0
              onMoved: value => {
                         panelContent.globalBrightness = value;
                         panelContent.applyGlobalBrightness(value);
                       }
              onPressedChanged: (pressed, value) => {
                                  panelContent.globalBrightnessChanging = pressed;
                                  panelContent.globalBrightness = value;
                                  panelContent.applyGlobalBrightness(value);
                                }
              Layout.fillWidth: true
              Layout.preferredHeight: Style.quickPanelSliderHeight
              text: ""
            }

            NText {
              numeric: true
              text: panelContent.globalBrightnessCapableMonitors > 0 ? Math.round(panelContent.globalBrightness * 100) + "%" : "N/A"
              Layout.preferredWidth: Style.percentReadoutWidth
              horizontalAlignment: Text.AlignRight
              color: Colors.onShellSecondary
              pointSize: Style.fontSizeS
              Layout.alignment: Qt.AlignVCenter
            }
          }
        }

        // ---- Per-monitor sliders ----
        NPanelSection {
          Layout.fillWidth: true
          Layout.topMargin: (panelContent.globalBrightnessCapableMonitors <= 1 || !panelContent.resolveWidgetSetting("applyToAllMonitors", false)) ? Style.marginM : 0
          text: I18n.tr("panels.display.section-monitors")
          visible: (Quickshell.screens || []).length > 0
        }

        Repeater {
          model: Quickshell.screens || []
          delegate: ColumnLayout {
            id: monitorDelegate
            Layout.fillWidth: true
            spacing: 0

            readonly property var brightnessState: NosdCore.topic("hardware.brightness").data
            readonly property int brightnessRev: NosdCore.topic("hardware.brightness").rev
            readonly property string outputName: modelData ? modelData.name : ""
            readonly property var brightnessDevice: {
              const rev = monitorDelegate.brightnessRev;
              if (rev < 0 || monitorDelegate.outputName === "")
                return null;
              return HardwareUi.brightnessDeviceForScreen(NosdCore.listModel("hardware.brightness"), monitorDelegate.brightnessState, monitorDelegate.outputName, Settings.data.brightness.backlightDeviceMappings, Settings.data.brightness.enableDdcSupport);
            }
            property real localBrightness: brightnessDevice ? brightnessDevice.brightness : 0.5
            property bool localBrightnessChanging: false
            readonly property real compositorScale: CompositorUi.getDisplayScale(modelData.name)

            onBrightnessDeviceChanged: {
              if (monitorDelegate.brightnessDevice && !monitorDelegate.localBrightnessChanging)
                monitorDelegate.localBrightness = monitorDelegate.brightnessDevice.brightness || 0;
            }
            Component.onCompleted: {
              if (monitorDelegate.brightnessDevice)
                monitorDelegate.localBrightness = monitorDelegate.brightnessDevice.brightness || 0;
            }
            Connections {
              target: NosdCore.topic("hardware.brightness")
              function onRevChanged() {
                Qt.callLater(() => {
                  if (monitorDelegate.brightnessDevice && !monitorDelegate.localBrightnessChanging)
                    monitorDelegate.localBrightness = monitorDelegate.brightnessDevice.brightness || 0;
                });
              }
            }
            Timer {
              id: screenBrightnessDebounce
              interval: 33
              repeat: false
              onTriggered: {
                if (monitorDelegate.brightnessDevice) {
                  NosdCore.call("hardware.set_brightness", {
                    "value": monitorDelegate.localBrightness,
                    "device": monitorDelegate.brightnessDevice.device
                  });
                }
              }
            }
            function applyBrightness(value) {
              monitorDelegate.localBrightness = value;
              screenBrightnessDebounce.restart();
            }

            Item {
              Layout.fillWidth: true
              Layout.preferredHeight: Style.quickPanelRowHeight

              RowLayout {
                anchors.fill: parent
                anchors.leftMargin: Style.marginM
                anchors.rightMargin: Style.marginM
                spacing: Style.marginM

                NText {
                  Layout.fillWidth: true
                  text: modelData.name || "Unknown"
                  pointSize: Style.fontSizeM
                  elide: Text.ElideRight
                }

                NText {
                  text: Math.round(modelData.width * compositorScale) + "x" + Math.round(modelData.height * compositorScale)
                  pointSize: Style.fontSizeS
                  color: Colors.onShellTertiary
                }
              }
            }

            Item {
              Layout.fillWidth: true
              Layout.preferredHeight: Style.quickPanelRowHeight

              RowLayout {
                anchors.fill: parent
                anchors.leftMargin: Style.marginM
                anchors.rightMargin: Style.marginM
                spacing: Style.marginS

                NIcon {
                  icon: HardwareUi.brightnessIcon(monitorDelegate.brightnessDevice ? monitorDelegate.brightnessDevice.brightness : 0)
                  pointSize: Style.fontSizeXL
                  color: Colors.onShell
                }

                NValueSlider {
                  id: brightnessSlider
                  from: 0
                  to: 1
                  value: monitorDelegate.localBrightness
                  stepSize: 0.01
                  enabled: monitorDelegate.brightnessDevice !== null
                  onMoved: value => {
                             if (monitorDelegate.brightnessDevice)
                               monitorDelegate.applyBrightness(value);
                           }
                  onPressedChanged: (pressed, value) => {
                                      monitorDelegate.localBrightnessChanging = pressed;
                                      if (monitorDelegate.brightnessDevice)
                                        monitorDelegate.applyBrightness(value);
                                    }
                  Layout.fillWidth: true
                  Layout.preferredHeight: Style.quickPanelSliderHeight
                  text: monitorDelegate.brightnessDevice ? Math.round(monitorDelegate.localBrightness * 100) + "%" : "N/A"
                }
              }
            }
          }
        }

        Item {
          Layout.preferredHeight: Style.marginS
        }
      }
    }
  }
}

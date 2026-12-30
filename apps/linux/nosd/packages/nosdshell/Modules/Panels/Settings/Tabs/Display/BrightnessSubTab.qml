import Nosd.Core 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import qs.Commons
import qs.Services.Compositor
import qs.Services.Hardware
import qs.Widgets

ColumnLayout {
  id: root
  spacing: Style.settingsGroupSpacing
  Layout.fillWidth: true

  // §3.5.4 — one SettingsGroup per monitor: an identity row, a DCCSlider
  // brightness row and, for internal panels, a backlight-device Option row.
  Repeater {
    model: Quickshell.screens || []
    delegate: NSettingsGroup {
      id: monitorGroup
      Layout.fillWidth: true

      readonly property var brightnessState: NosdCore.topic("hardware.brightness").data
      readonly property int brightnessRev: NosdCore.topic("hardware.brightness").rev
      readonly property string outputName: modelData ? modelData.name : ""
      readonly property var brightnessDevice: {
        const rev = monitorGroup.brightnessRev;
        if (rev < 0 || monitorGroup.outputName === "")
          return null;
        return HardwareUi.brightnessDeviceForScreen(NosdCore.listModel("hardware.brightness"), monitorGroup.brightnessState, monitorGroup.outputName, Settings.data.brightness.backlightDeviceMappings, Settings.data.brightness.enableDdcSupport);
      }
      readonly property var backlightDevices: {
        const rev = monitorGroup.brightnessRev;
        if (rev < 0)
          return [];
        return HardwareUi.brightnessRows(NosdCore.listModel("hardware.brightness"));
      }
      property real localBrightness: 0.5
      property bool localBrightnessChanging: false
      readonly property string automaticOptionLabel: {
        var baseLabel = I18n.tr("panels.display.monitors-backlight-device-auto-option");
        var first = monitorGroup.backlightDevices.length > 0 ? monitorGroup.backlightDevices[0] : null;
        var autoDevicePath = first ? (first.path || first.device || "") : "";
        if (autoDevicePath === "")
          return baseLabel;

        var autoDeviceName = HardwareUi.getBacklightDeviceName(autoDevicePath) || autoDevicePath;
        return baseLabel + "(" + autoDeviceName + ")";
      }
      readonly property var backlightDeviceOptions: {
        var options = [
              {
                "key": "",
                "name": automaticOptionLabel
              }
            ];

        var devices = monitorGroup.backlightDevices;
        for (var i = 0; i < devices.length; i++) {
          var row = devices[i];
          var devicePath = row.path || row.device || "";
          var deviceName = HardwareUi.getBacklightDeviceName(devicePath) || row.device || devicePath;
          options.push({
                         "key": devicePath,
                         "name": deviceName
                       });
        }
        return options;
      }

      onBrightnessDeviceChanged: {
        if (monitorGroup.brightnessDevice && !monitorGroup.localBrightnessChanging)
          monitorGroup.localBrightness = monitorGroup.brightnessDevice.brightness || 0;
      }
      Component.onCompleted: {
        if (monitorGroup.brightnessDevice && !monitorGroup.localBrightnessChanging)
          monitorGroup.localBrightness = monitorGroup.brightnessDevice.brightness || 0;
      }

      Connections {
        target: NosdCore.topic("hardware.brightness")
        function onRevChanged() {
          Qt.callLater(() => {
            if (monitorGroup.brightnessDevice && !monitorGroup.localBrightnessChanging)
              monitorGroup.localBrightness = monitorGroup.brightnessDevice.brightness || 0;
          });
        }
      }
      Timer {
        id: debounceTimer
        interval: 120
        repeat: false
        onTriggered: {
          if (monitorGroup.brightnessDevice && Math.abs(monitorGroup.localBrightness - monitorGroup.brightnessDevice.brightness) >= 0.005) {
            NosdCore.call("hardware.set_brightness", {
              "value": monitorGroup.localBrightness,
              "device": monitorGroup.brightnessDevice.device
            });
          }
        }
      }

      NDccRow {
        interactive: false
        Layout.fillWidth: true

        RowLayout {
          Layout.fillWidth: true
          Layout.alignment: Qt.AlignBottom
          spacing: Style.marginM

          NIcon {
            icon: monitorGroup.brightnessDevice && monitorGroup.brightnessDevice.method == "internal" ? "device-laptop" : "device-desktop"
            pointSize: Style.fontSizeXL
            color: Colors.onShell
            Layout.alignment: Qt.AlignVCenter
          }

          NText {
            text: modelData.name || "Unknown"
            pointSize: Style.fontSizeL
            font.weight: Style.fontWeightSemiBold
            Layout.alignment: Qt.AlignBottom
          }

          NText {
            Layout.fillWidth: true
            readonly property real compositorScale: CompositorUi.getDisplayScale(modelData.name)
            text: {
              I18n.tr("system.monitor-description", {
                        "model": modelData.model,
                        "width": modelData.width * compositorScale,
                        "height": modelData.height * compositorScale,
                        "scale": compositorScale
                      });
            }
            pointSize: Style.fontSizeS
            color: Colors.onShellTertiary
            wrapMode: Text.WordWrap
            horizontalAlignment: Text.AlignRight
            Layout.alignment: Qt.AlignBottom
          }
        }
      }

      NValueSlider {
        id: brightnessSlider
        Layout.fillWidth: true
        visible: monitorGroup.brightnessDevice !== null
        label: I18n.tr("common.brightness")
        description: !monitorGroup.brightnessDevice ? (!Settings.data.brightness.enableDdcSupport ? I18n.tr("panels.display.monitors-brightness-unavailable-ddc-disabled") : I18n.tr("panels.display.monitors-brightness-unavailable-generic")) : ""
        text: monitorGroup.brightnessDevice ? Math.round(monitorGroup.localBrightness * 100) + "%" : "N/A"
        from: 0
        to: 1
        value: monitorGroup.localBrightness
        stepSize: 0.01
        enabled: monitorGroup.brightnessDevice !== null
        onMoved: value => {
          if (monitorGroup.brightnessDevice) {
            monitorGroup.localBrightness = value;
            debounceTimer.restart();
          }
        }
        onPressedChanged: (pressed, value) => {
          monitorGroup.localBrightnessChanging = pressed;
          if (monitorGroup.brightnessDevice) {
            monitorGroup.localBrightness = value;
            debounceTimer.restart();
          }
        }
      }

      NComboBox {
        Layout.fillWidth: true
        visible: monitorGroup.brightnessDevice && monitorGroup.brightnessDevice.method === "internal"
        label: I18n.tr("panels.display.monitors-backlight-device-label")
        model: backlightDeviceOptions
        currentKey: HardwareUi.mappedBacklightDevice(Settings.data.brightness.backlightDeviceMappings, monitorGroup.outputName) || ""
        onSelected: key => {
          Settings.data.brightness.backlightDeviceMappings = HardwareUi.updatedBacklightMappings(Settings.data.brightness.backlightDeviceMappings, monitorGroup.outputName, key);
        }
      }
    }
  }

  NSettingsGroup {
    Layout.fillWidth: true

    NSpinBox {
      Layout.fillWidth: true
      label: I18n.tr("panels.display.monitors-brightness-step-label")
      minimum: 1
      maximum: 50
      value: Settings.data.brightness.brightnessStep
      stepSize: 1
      suffix: "%"
      onValueChanged: Settings.data.brightness.brightnessStep = value
      defaultValue: Settings.getDefaultValue("brightness.brightnessStep")
    }

    NToggle {
      Layout.fillWidth: true
      label: I18n.tr("panels.display.monitors-enforce-minimum-label")
      checked: Settings.data.brightness.enforceMinimum
      onToggled: checked => Settings.data.brightness.enforceMinimum = checked
      defaultValue: Settings.getDefaultValue("brightness.enforceMinimum")
    }

    NToggle {
      Layout.fillWidth: true
      label: I18n.tr("panels.display.monitors-external-brightness-label")
      checked: Settings.data.brightness.enableDdcSupport
      onToggled: checked => {
        Settings.data.brightness.enableDdcSupport = checked;
      }
      defaultValue: Settings.getDefaultValue("brightness.enableDdcSupport")
    }
  }
}

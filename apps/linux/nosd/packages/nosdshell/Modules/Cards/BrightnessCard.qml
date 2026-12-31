import Nosd.Core 1.0
import QtQuick
import QtQuick.Layouts
import Quickshell
import qs.Commons
import qs.Services.Hardware
import qs.Widgets

// Brightness control card for the ControlCenter
NBox {
  id: root

  Layout.fillWidth: true
  clip: true

  readonly property var brightnessState: NosdCore.topic("hardware.brightness").data
  readonly property int brightnessRev: NosdCore.topic("hardware.brightness").rev
  // Get the primary monitor (first screen)
  readonly property string screenName: Quickshell.screens.length > 0 ? Quickshell.screens[0].name : ""
  readonly property var brightnessDevice: {
    const rev = root.brightnessRev;
    if (rev < 0 || root.screenName === "")
      return null;
    return HardwareUi.brightnessDeviceForScreen(NosdCore.listModel("hardware.brightness"), root.brightnessState, root.screenName, Settings.data.brightness.backlightDeviceMappings, Settings.data.brightness.enableDdcSupport);
  }

  property real localBrightness: brightnessDevice ? (brightnessDevice.brightness || 0) : 0
  property bool localBrightnessChanging: false

  onBrightnessDeviceChanged: {
    if (brightnessDevice && !localBrightnessChanging)
      localBrightness = brightnessDevice.brightness || 0;
  }

  // Update local brightness when monitor changes
  Connections {
    target: NosdCore.topic("hardware.brightness")
    function onRevChanged() {
      Qt.callLater(() => {
        if (root.brightnessDevice && !root.localBrightnessChanging)
          root.localBrightness = root.brightnessDevice.brightness || 0;
      });
    }
  }

  // Timer to debounce brightness changes - only runs when user is changing slider
  Timer {
    id: debounceTimer
    interval: 100
    running: false
    repeat: false
    onTriggered: {
      if (root.brightnessDevice && Math.abs(root.localBrightness - root.brightnessDevice.brightness) > 0.009) {
        NosdCore.call("hardware.set_brightness", {
          "value": root.localBrightness,
          "device": root.brightnessDevice.device
        });
      }
    }
  }

  RowLayout {
    anchors.fill: parent
    anchors.margins: Style.marginM
    spacing: Style.marginM

    // Brightness Section
    ColumnLayout {
      spacing: Style.marginXXS
      Layout.fillWidth: true
      Layout.preferredWidth: 0
      opacity: brightnessDevice ? 1.0 : 0.5
      enabled: brightnessDevice !== null

      // Brightness Header
      RowLayout {
        Layout.fillWidth: true
        spacing: Style.marginXS

        NIconButton {
          icon: {
            if (!root.brightnessDevice)
              return "brightness-low";
            const brightness = root.brightnessDevice.brightness || 0;
            if (brightness <= 0.001)
              return "sun-off";
            return brightness <= 0.5 ? "brightness-low" : "brightness-high";
          }
          baseSize: Style.baseWidgetSize * 0.5
          colorFg: Colors.mOnSurface
          colorBg: "transparent"
          colorBgHover: Colors.mHover
          colorFgHover: Colors.mOnHover
        }

        NText {
          text: root.brightnessDevice ? I18n.tr("common.brightness") : "No display"
          pointSize: Style.fontSizeXS
          color: Colors.mOnSurfaceVariant
          elide: Text.ElideRight
          Layout.fillWidth: true
          Layout.preferredWidth: 0
        }

        NText {
          numeric: true
          text: root.brightnessDevice ? Math.round(localBrightness * 100) + "%" : "N/A"
          pointSize: Style.fontSizeXS
          color: Colors.mOnSurfaceVariant
          opacity: root.brightnessDevice ? 1.0 : 0.5
        }
      }

      // Brightness Slider
      NSlider {
        id: brightnessSlider
        Layout.fillWidth: true
        from: 0
        to: 1
        value: localBrightness
        stepSize: 0.01
        onMoved: {
          localBrightness = value;
          debounceTimer.restart();
        }
        onPressedChanged: localBrightnessChanging = pressed
        tooltipText: `${Math.round(localBrightness * 100)}%`
        tooltipDirection: "bottom"

        // MouseArea to handle wheel events when hovering over the slider
        MouseArea {
          anchors.fill: parent
          hoverEnabled: true
          acceptedButtons: Qt.NoButton
          propagateComposedEvents: true

          onWheel: wheel => {
                     if (!brightnessSlider.enabled || !root.brightnessDevice) {
                       wheel.accepted = false;
                       return;
                     }
                     const delta = wheel.angleDelta.y || wheel.angleDelta.x;
                     const step = Settings.data.brightness.brightnessStep / 100.0; // Convert percentage to 0-1 range
                     const increment = delta > 0 ? step : -step;
                     const newValue = Math.max(0, Math.min(1, localBrightness + increment));
                     localBrightness = newValue;
                     debounceTimer.restart();
                     wheel.accepted = true;
                   }
        }
      }
    }
  }
}

import Nosd.Core 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import qs.Commons
import qs.Modules.MainScreen
import qs.Services.Hardware
import qs.Services.Power
import qs.Services.UI
import qs.Widgets

SmartPanel {
  id: root

  dimsBackground: false

  preferredWidth: Math.round(260 * Style.uiScaleRatio)

  panelContent: Item {
    id: panelContent
    objectName: "batteryPanelContent"

    property real contentPreferredHeight: Math.min(mainLayout.implicitHeight + Style.margin2M, (root.screen?.height ?? 1080) * 0.7)

    readonly property var batteryWidgetMetadata: BarWidgetRegistry.widgetMetadata["Battery"]
    readonly property var batteryState: NosdCore.topic("hardware.battery").data
    readonly property var batteryModel: NosdCore.listModel("hardware.battery")
    readonly property var bluetoothModel: NosdCore.listModel("bluetooth.devices")
    readonly property int batteryRev: NosdCore.topic("hardware.battery").rev
    readonly property int bluetoothRev: NosdCore.topic("bluetooth.devices").rev
    readonly property var profileData: NosdCore.topic("hardware.power_profile").data
    readonly property int profileRev: NosdCore.topic("hardware.power_profile").rev
    readonly property var laptopBatteries: {
      const rev = panelContent.batteryRev;
      if (rev < 0)
        return [];
      return HardwareUi.batteryLaptopDevices(panelContent.batteryModel);
    }
    readonly property var bluetoothBatteries: {
      const rev = panelContent.bluetoothRev;
      const bRev = panelContent.batteryRev;
      if (rev < 0 || bRev < 0)
        return [];
      return HardwareUi.bluetoothBatteryDevices(panelContent.bluetoothModel, rev);
    }
    readonly property bool profilesAvailable: panelContent.profileData.available === true
    readonly property var powerProfiles: ["power-saver", "balanced", "performance"]
    property int profileIndex: {
      const rev = panelContent.profileRev;
      return HardwareUi.powerProfileIndex(rev >= 0 ? (panelContent.profileData.activeProfile || "") : "");
    }
    readonly property bool showPowerProfiles: panelID ? panelID.showPowerProfiles : resolveWidgetSetting("showPowerProfiles", false)
    readonly property bool showPerformanceMode: panelID ? panelID.showPerformanceMode : resolveWidgetSetting("showPerformanceMode", false)

    function setProfileByIndex(idx) {
      profileIndex = idx;
      NosdCore.call("hardware.set_power_profile", {
        "profile": HardwareUi.powerProfileFromIndex(idx)
      });
    }

    // Fallback for a panel opened without a widget (IPC, no instance injected):
    // resolve the first Battery entry across the effective widget lists — the
    // same objects the widget reads, so settings writes apply live without
    // going through the BarService instance registry. Search the dock plugin
    // entries first: in fashion mode getBarWidgetsForScreen().right still
    // carries the unused status-bar template, whose static Battery entry would
    // otherwise shadow the live dock.plugins entry.
    function resolveWidgetSetting(key, defaultValue) {
      var widgets = Settings.getBarWidgetsForScreen(root.screen ? root.screen.name : "");
      var lists = [widgets.dock, widgets.left, widgets.center, widgets.right];
      for (var s = 0; s < lists.length; s++) {
        var list = lists[s];
        if (!list)
          continue;
        for (var i = 0; i < list.length; i++) {
          var e = list[i];
          if (e && e.id === "Battery" && e[key] !== undefined)
            return e[key];
        }
      }
      if (batteryWidgetMetadata && batteryWidgetMetadata[key] !== undefined)
        return batteryWidgetMetadata[key];
      return defaultValue;
    }

    Connections {
      target: NosdCore.topic("hardware.power_profile")
      function onRevChanged() {
        panelContent.profileIndex = HardwareUi.powerProfileIndex(panelContent.profileData.activeProfile || "");
      }
    }

    NScrollView {
      id: scrollView
      anchors.fill: parent
      horizontalPolicy: ScrollBar.AlwaysOff
      verticalPolicy: ScrollBar.AsNeeded
      reserveScrollbarSpace: false

      ColumnLayout {
        id: mainLayout
        width: scrollView.availableWidth
        spacing: Style.marginS

        // ---- Battery ----
        NPanelSection {
          text: I18n.tr("common.battery")
          Layout.fillWidth: true
          Layout.topMargin: Style.marginM
          visible: panelContent.laptopBatteries.length > 0 || panelContent.bluetoothBatteries.length > 0
        }

        Repeater {
          // Model is index keys, not the entries: boxing the JS-array model
          // turns the UPowerDevice refs into raw pointers (CODING_STANDARDS
          // "QML 规则"). The delegate resolves the live JS entry itself.
          model: panelContent.laptopBatteries.map((_, i) => i)
          delegate: BatteryRow {
            device: panelContent.laptopBatteries[index]
          }
        }

        Repeater {
          // Index-key model — see the comment on the laptopBatteries Repeater
          // above (CODING_STANDARDS "QML 规则").
          model: panelContent.bluetoothBatteries.map((_, i) => i)
          delegate: BatteryRow {
            device: panelContent.bluetoothBatteries[index]
          }
        }

        NText {
          Layout.fillWidth: true
          Layout.leftMargin: Style.marginM
          Layout.rightMargin: Style.marginM
          Layout.preferredHeight: Style.quickPanelRowHeight
          visible: panelContent.laptopBatteries.length === 0 && panelContent.bluetoothBatteries.length === 0
          text: I18n.tr("battery.no-battery-detected")
          pointSize: Style.fontSizeM
          color: Colors.onShellSecondary
          verticalAlignment: Text.AlignVCenter
        }

        // ---- Power profile ----
        NPanelSection {
          text: I18n.tr("battery.power-profile")
          Layout.fillWidth: true
          visible: panelContent.showPowerProfiles && panelContent.profilesAvailable
        }

        Item {
          Layout.fillWidth: true
          Layout.preferredHeight: Style.quickPanelCompactRowHeight
          visible: panelContent.showPowerProfiles && panelContent.profilesAvailable

          RowLayout {
            anchors.fill: parent
            anchors.leftMargin: Style.marginM
            anchors.rightMargin: Style.marginM
            spacing: Style.marginM

            NText {
              Layout.fillWidth: true
              text: HardwareUi.powerProfileName(HardwareUi.powerProfileFromIndex(panelContent.profileIndex), panelContent.profilesAvailable)
              pointSize: Style.fontSizeM
              elide: Text.ElideRight
            }

            NIcon {
              icon: "powersaver"
              pointSize: Style.fontSizeS
              color: HardwareUi.powerProfileIcon(panelContent.profileData.activeProfile || "", panelContent.profilesAvailable) === "powersaver" ? Colors.accent : Colors.onShellTertiary
            }

            NIcon {
              icon: "balanced"
              pointSize: Style.fontSizeS
              color: HardwareUi.powerProfileIcon(panelContent.profileData.activeProfile || "", panelContent.profilesAvailable) === "balanced" ? Colors.accent : Colors.onShellTertiary
            }

            NIcon {
              icon: "performance"
              pointSize: Style.fontSizeS
              color: HardwareUi.powerProfileIcon(panelContent.profileData.activeProfile || "", panelContent.profilesAvailable) === "performance" ? Colors.accent : Colors.onShellTertiary
            }
          }
        }

        NValueSlider {
          objectName: "batteryPowerProfileSlider"
          Layout.fillWidth: true
          Layout.leftMargin: Style.marginM
          Layout.rightMargin: Style.marginM
          Layout.preferredHeight: Style.quickPanelSliderHeight
          visible: panelContent.showPowerProfiles && panelContent.profilesAvailable
          from: 0
          to: 2
          stepSize: 1
          snapAlways: true
          value: panelContent.profileIndex
          enabled: panelContent.profilesAvailable
          onPressedChanged: (pressed, v) => {
            if (!pressed) {
              panelContent.setProfileByIndex(v);
            }
          }
          onMoved: v => {
            panelContent.profileIndex = v;
          }
        }

        // Performance mode toggle (opt-in)
        Item {
          objectName: "batteryPerformanceModeRow"
          Layout.fillWidth: true
          Layout.preferredHeight: Style.quickPanelRowHeight
          Layout.topMargin: Style.marginS
          visible: panelContent.showPerformanceMode

          RowLayout {
            anchors.fill: parent
            anchors.leftMargin: Style.marginM
            anchors.rightMargin: Style.marginS
            spacing: Style.marginS

            NIcon {
              icon: PerformanceModeState.performanceMode ? "rocket" : "rocket-off"
              pointSize: Style.fontSizeXL
              color: PerformanceModeState.performanceMode ? Colors.accent : Colors.onShellTertiary
            }

            NText {
              Layout.fillWidth: true
              text: I18n.tr("toast.performance-mode.label")
              pointSize: Style.fontSizeM
              elide: Text.ElideRight
            }

            NToggle {
              Layout.fillWidth: false
              checked: PerformanceModeState.performanceMode
              onToggled: checked => PerformanceModeState.setPerformanceMode(checked)
            }
          }
        }

        Item {
          Layout.preferredHeight: Style.marginS
        }
      }
    }
  }

  component BatteryRow: ColumnLayout {
    id: batteryRow

    property var device: null

    spacing: Style.marginXXS
    Layout.fillWidth: true
    readonly property real warningThreshold: Settings.data.systemMonitor.batteryWarningThreshold
    readonly property real criticalThreshold: Settings.data.systemMonitor.batteryCriticalThreshold

    Item {
      Layout.fillWidth: true
      Layout.preferredHeight: Style.quickPanelRowHeight

      RowLayout {
        anchors.fill: parent
        anchors.leftMargin: Style.marginM
        anchors.rightMargin: Style.marginM
        spacing: Style.marginS

        NIcon {
          icon: HardwareUi.batteryIcon(HardwareUi.batteryPercentage(batteryRow.device), HardwareUi.isBatteryCharging(batteryRow.device), HardwareUi.isBatteryPluggedIn(batteryRow.device), HardwareUi.isBatteryReady(batteryRow.device))
          color: (HardwareUi.isBatteryCharging(batteryRow.device) || HardwareUi.isBatteryPluggedIn(batteryRow.device)) ? Colors.accent : (HardwareUi.isBatteryCritical(batteryRow.device, batteryRow.criticalThreshold) || HardwareUi.isBatteryLow(batteryRow.device, batteryRow.warningThreshold, batteryRow.criticalThreshold)) ? Colors.mError : Colors.onShell
          pointSize: Style.fontSizeXL
        }

        NText {
          Layout.fillWidth: true
          text: HardwareUi.batteryDeviceName(batteryRow.device, panelContent.laptopBatteries.length) || I18n.tr("common.battery")
          pointSize: Style.fontSizeM
          elide: Text.ElideRight

          MouseArea {
            anchors.fill: parent
            hoverEnabled: true
            onEntered: {
              if (batteryRow.device && batteryRow.device.healthSupported) {
                TooltipService.show(parent, `${I18n.tr("battery.battery-health")}: ${Math.round(batteryRow.device.healthPercentage)}%`);
              }
            }
            onExited: TooltipService.hide()
          }
        }

        NText {
          text: `${HardwareUi.batteryPercentage(batteryRow.device)}%`
          pointSize: Style.fontSizeS
          font.weight: Font.DemiBold
          color: (HardwareUi.isBatteryCharging(batteryRow.device) || HardwareUi.isBatteryPluggedIn(batteryRow.device)) ? Colors.accent : Colors.onShellSecondary
        }
      }
    }

    Item {
      Layout.fillWidth: true
      Layout.preferredHeight: Style.quickPanelSliderHeight

      RowLayout {
        anchors.fill: parent
        anchors.leftMargin: Style.marginM
        anchors.rightMargin: Style.marginM
        spacing: Style.marginM

        NLinearGauge {
          Layout.fillWidth: true
          Layout.preferredHeight: Style.progressTrackHeight
          orientation: Qt.Horizontal
          ratio: Math.max(0, Math.min(1, HardwareUi.batteryPercentage(batteryRow.device) / 100))
          fillColor: (HardwareUi.isBatteryCritical(batteryRow.device, batteryRow.criticalThreshold) || HardwareUi.isBatteryLow(batteryRow.device, batteryRow.warningThreshold, batteryRow.criticalThreshold)) ? Colors.mError : Colors.accent
        }

        NText {
          text: HardwareUi.batteryTimeRemainingText(batteryRow.device)
          pointSize: Style.fontSizeXS
          color: Colors.onShellTertiary
        }
      }
    }
  }
}

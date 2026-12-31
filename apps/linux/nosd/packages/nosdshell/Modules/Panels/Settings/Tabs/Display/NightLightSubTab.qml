import Nosd.Core 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.Commons
import qs.Services.Location
import qs.Services.UI
import qs.Widgets

ColumnLayout {
  id: root
  spacing: 0
  Layout.fillWidth: true

  property var timeOptions

  signal checkWlsunset

  NToggle {
    label: I18n.tr("panels.display.night-light-enable-label")
    checked: Settings.data.nightLight.enabled
    onToggled: checked => {
      if (checked) {
        root.checkWlsunset();
      } else {
        Settings.data.nightLight.enabled = false;
        Settings.data.nightLight.forced = false;
        NightLightService.apply();
        ToastService.showNotice(I18n.tr("common.night-light"), I18n.tr("common.disabled"), "nightlight-off");
      }
    }
  }

  // SettingsGroup gap: 15 px between two groups (DESIGN §3.5.4)
  NDccGap {
    Layout.fillWidth: true
  }
  // Enabled group: labelled slider/combo/toggle rows share one card with the
  // 1 px seam (settingsgroup.cpp:46, DESIGN §3.5.4). Hidden manual-schedule
  // rows drop out of the sibling scan automatically.
  NSettingsGroup {
    visible: Settings.data.nightLight.enabled
    Layout.fillWidth: true

    NValueSlider {
      id: nightSlider
      Layout.fillWidth: true
      label: I18n.tr("panels.display.night-light-temperature-night")
      from: 1000
      to: 6500
      stepSize: 1
      value: Settings.data.nightLight.nightTemp
      defaultValue: Settings.getDefaultValue("nightLight.nightTemp")
      showReset: true
      text: Math.round(value) + "K"

      onMoved: v => {
        var dayTemp = parseInt(Settings.data.nightLight.dayTemp);
        var x = Math.round(v);
        if (!isNaN(dayTemp)) {
          var maxNight = dayTemp - 500;
          x = Math.min(maxNight, Math.max(1000, x));
        } else {
          x = Math.max(1000, x);
        }
        Settings.data.nightLight.nightTemp = x;
      }
    }

    NValueSlider {
      id: daySlider
      Layout.fillWidth: true
      label: I18n.tr("panels.display.night-light-temperature-day")
      from: 1000
      to: 6500
      stepSize: 1
      value: Settings.data.nightLight.dayTemp
      defaultValue: Settings.getDefaultValue("nightLight.dayTemp")
      showReset: true
      text: Math.round(value) + "K"

      onMoved: v => {
        var nightTemp = parseInt(Settings.data.nightLight.nightTemp);
        var x = Math.round(v);
        if (!isNaN(nightTemp)) {
          var minDay = nightTemp + 500;
          x = Math.max(minDay, Math.min(6500, x));
        } else {
          x = Math.min(6500, x);
        }
        Settings.data.nightLight.dayTemp = x;
      }
    }

    NToggle {
      label: I18n.tr("panels.display.night-light-auto-schedule-label")
      description: NosdCore.topic("weather.state").data.stableName ? I18n.tr("panels.display.night-light-auto-schedule-description", {
                                                          "location": NosdCore.topic("weather.state").data.stableName
                                                        }) : I18n.tr("panels.display.night-light-auto-schedule-description-unset")
      checked: Settings.data.nightLight.autoSchedule
      onToggled: checked => Settings.data.nightLight.autoSchedule = checked
    }

    NDccHead {
      label: I18n.tr("panels.display.night-light-manual-schedule-label")
      visible: !Settings.data.nightLight.autoSchedule && !Settings.data.nightLight.forced
      Layout.fillWidth: true
    }

    NComboBox {
      label: I18n.tr("panels.display.night-light-manual-schedule-sunrise")
      model: root.timeOptions
      currentKey: Settings.data.nightLight.manualSunrise
      placeholder: I18n.tr("panels.display.night-light-manual-schedule-select-start")
      onSelected: key => Settings.data.nightLight.manualSunrise = key
      visible: !Settings.data.nightLight.autoSchedule && !Settings.data.nightLight.forced
    }

    NComboBox {
      label: I18n.tr("panels.display.night-light-manual-schedule-sunset")
      model: root.timeOptions
      currentKey: Settings.data.nightLight.manualSunset
      placeholder: I18n.tr("panels.display.night-light-manual-schedule-select-stop")
      onSelected: key => Settings.data.nightLight.manualSunset = key
      visible: !Settings.data.nightLight.autoSchedule && !Settings.data.nightLight.forced
    }

    NToggle {
      label: I18n.tr("panels.display.night-light-force-activation-label")
      checked: Settings.data.nightLight.forced
      onToggled: checked => {
        Settings.data.nightLight.forced = checked;
        if (checked && !Settings.data.nightLight.enabled) {
          root.checkWlsunset();
        } else {
          NightLightService.apply();
        }
      }
    }
  }
}

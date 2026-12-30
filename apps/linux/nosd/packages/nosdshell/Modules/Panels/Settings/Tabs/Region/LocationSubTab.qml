import Nosd.Core 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.Commons
import qs.Services.Location
import qs.Widgets

ColumnLayout {
  id: root
  spacing: 0
  Layout.fillWidth: true

  readonly property var weatherState: NosdCore.topic("weather.state").data
  readonly property bool locationConfigured: Settings.data.location.name !== "" || Settings.data.location.autoLocate
  readonly property bool coordinatesReady: weatherState.coordinatesReady === true
  readonly property bool isFetchingWeather: weatherState.isFetching === true
  readonly property string stableName: weatherState.stableName || ""
  readonly property string displayCoordinates: {
    if (!root.coordinatesReady)
      return "";
    const lat = parseFloat(weatherState.latitude || "");
    const lon = parseFloat(weatherState.longitude || "");
    if (isNaN(lat) || isNaN(lon))
      return "";
    return `${lat.toFixed(4)}, ${lon.toFixed(4)}`;
  }

  NosdSubscription {
    topics: ["weather.state"]
    active: root.visible
  }

  // Language

  // SettingsGroup 1: one DDE SettingsGroup -- rows stack with the
  // 1 px seam of settingsgroup.cpp:46 (DESIGN §3.5.4)
  NSettingsGroup {
    Layout.fillWidth: true
    NComboBox {
      Layout.fillWidth: true
      label: I18n.tr("panels.general.language-select-label")
      defaultValue: Settings.getDefaultValue("general.language")
      model: [
        {
          "key": "",
          "name": I18n.tr("panels.general.language-select-auto-detect") + " (" + I18n.systemDetectedLangCode + ")"
        }
      ].concat(I18n.availableLanguages.map(function (langCode) {
        return {
          "key": langCode,
          "name": langCode
        };
      }))
      currentKey: Settings.data.general.language
      settingsPath: "general.language"
      onSelected: key => {
        // Need to change language on next frame using "callLater" or it will pull the rug below our feet: the NComboBox would be rebuilt immediately before it can close properly.
        Qt.callLater(() => {
          Settings.data.general.language = key;
          if (key === "") {
            I18n.detectLanguage(); // Re-detect system language if "Automatic" is selected
          } else {
            I18n.setLanguage(key); // Set specific language
          }
        });
      }
    }
  }

  // Location

  // SettingsGroup gap: 15 px between two groups (DESIGN §3.5.4)
  NDccGap {
    Layout.fillWidth: true
  }
  // SettingsGroup 2: one DDE SettingsGroup -- rows stack with the
  // 1 px seam of settingsgroup.cpp:46 (DESIGN §3.5.4)
  NSettingsGroup {
    Layout.fillWidth: true

    // Auto-locate: title column + trailing action button + switch.
    NDccRow {
      Layout.fillWidth: true

      NLabel {
        label: I18n.tr("panels.location.auto-locate-label")
        labelWeight: Style.fontWeightRegular
        Layout.fillWidth: true
      }

      NButton {
        text: I18n.tr("panels.location.geolocate-now-button")
        icon: "current-location"
        enabled: !root.isFetchingWeather
        onClicked: NosdCore.call("weather.geolocate", {})
        Layout.alignment: Qt.AlignVCenter
      }

      NToggle {
        checked: Settings.data.location.autoLocate
        onToggled: checked => Settings.data.location.autoLocate = checked
        defaultValue: Settings.getDefaultValue("location.autoLocate")
        Layout.alignment: Qt.AlignVCenter
      }
    }

    NTextInput {
      visible: !Settings.data.location.autoLocate
      Layout.fillWidth: true
      label: I18n.tr("panels.location.location-search-label")
      text: Settings.data.location.name
      placeholderText: I18n.tr("panels.location.location-search-placeholder")
      onEditingFinished: {
        // Verify the location has really changed to avoid extra resets
        var newLocation = text.trim();
        if (newLocation != Settings.data.location.name) {
          Settings.data.location.name = newLocation;
          NosdCore.call("weather.reset", {});
        }
      }
    }

    NDccRow {
      Layout.fillWidth: true
      interactive: false
      visible: root.coordinatesReady

      NText {
        text: I18n.tr("system.location-display", {
                        "name": root.stableName,
                        "coordinates": root.displayCoordinates
                      })
        pointSize: Style.fontSizeS
        color: Colors.onShellTertiary
        font.italic: true
        Layout.fillWidth: true
      }
    }

    NToggle {
      label: I18n.tr("panels.location.weather-enabled-label")
      checked: Settings.data.location.weatherEnabled
      onToggled: checked => Settings.data.location.weatherEnabled = checked
      defaultValue: Settings.getDefaultValue("location.weatherEnabled")
    }

    NToggle {
      label: I18n.tr("panels.location.weather-fahrenheit-label")
      checked: Settings.data.location.useFahrenheit
      onToggled: checked => Settings.data.location.useFahrenheit = checked
      visible: Settings.data.location.weatherEnabled
    }

    NToggle {
      label: I18n.tr("panels.location.weather-show-effects-label")
      checked: Settings.data.location.weatherShowEffects
      onToggled: checked => Settings.data.location.weatherShowEffects = checked
      visible: Settings.data.location.weatherEnabled
    }

    NToggle {
      label: I18n.tr("panels.location.weather-hide-city-label")
      checked: Settings.data.location.hideWeatherCityName
      onToggled: checked => Settings.data.location.hideWeatherCityName = checked
      visible: Settings.data.location.weatherEnabled
    }

    NToggle {
      label: I18n.tr("panels.location.weather-hide-timezone-label")
      checked: Settings.data.location.hideWeatherTimezone
      onToggled: checked => Settings.data.location.hideWeatherTimezone = checked
      visible: Settings.data.location.weatherEnabled
    }
  }
}

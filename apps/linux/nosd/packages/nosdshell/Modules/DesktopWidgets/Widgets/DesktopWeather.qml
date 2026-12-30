import Nosd.Core 1.0
import QtQuick
import QtQuick.Layouts
import Quickshell
import qs.Commons
import qs.Modules.DesktopWidgets
import qs.Services.Location
import qs.Widgets


DraggableDesktopWidget {
  id: root

  readonly property var weatherState: NosdCore.topic("weather.state").data
  readonly property var weatherData: {
    const w = root.weatherState.weather;
    return (w !== undefined && w !== null) ? w : null;
  }
  readonly property bool locationConfigured: Settings.data.location.name !== "" || Settings.data.location.autoLocate
  readonly property bool weatherReady: Settings.data.location.weatherEnabled && root.weatherData !== null
  readonly property int currentWeatherCode: weatherReady ? root.weatherData.current_weather.weathercode : 0
  readonly property real currentTemp: {
    if (!weatherReady)
      return 0;
    var temp = root.weatherData.current_weather.temperature;
    if (Settings.data.location.useFahrenheit) {
      temp = WeatherUi.celsiusToFahrenheit(temp);
    }
    return Math.round(temp);
  }
  readonly property real todayMax: {
    if (!weatherReady || !root.weatherData.daily || root.weatherData.daily.temperature_2m_max.length === 0)
      return 0;
    var temp = root.weatherData.daily.temperature_2m_max[0];
    if (Settings.data.location.useFahrenheit) {
      temp = WeatherUi.celsiusToFahrenheit(temp);
    }
    return Math.round(temp);
  }
  readonly property real todayMin: {
    if (!weatherReady || !root.weatherData.daily || root.weatherData.daily.temperature_2m_min.length === 0)
      return 0;
    var temp = root.weatherData.daily.temperature_2m_min[0];
    if (Settings.data.location.useFahrenheit) {
      temp = WeatherUi.celsiusToFahrenheit(temp);
    }
    return Math.round(temp);
  }

  NosdSubscription {
    topics: ["weather.state"]
    active: root.visible
  }
  readonly property string tempUnit: Settings.data.location.useFahrenheit ? "F" : "C"
  readonly property string locationName: {
    const chunks = Settings.data.location.name.split(",");
    return chunks[0];
  }

  implicitWidth: Math.round(Math.max(240 * widgetScale, contentLayout.implicitWidth + (root.showBackground ? Style.margin2M * widgetScale : 0)))
  implicitHeight: Math.round(64 * widgetScale + (root.showBackground ? Style.margin2M * widgetScale : 0))
  width: implicitWidth
  height: implicitHeight

  // Content clip matching the card's rounded corners; the base draws the background.
  Rectangle {
    id: weatherMask
    anchors.fill: parent
    color: "transparent"
    radius: root.roundedCorners ? Math.min(Math.round(Style.radiusWindow * root.widgetScale), Style.radiusWindow, width / 2, height / 2) : 0
    clip: true
    RowLayout {
      id: contentLayout
      anchors.fill: parent
      anchors.margins: root.showBackground ? Math.round(Style.marginM * widgetScale) : 0
      spacing: Math.round(Style.marginM * widgetScale)
      z: 2

      Item {
        Layout.preferredWidth: Math.round(64 * widgetScale)
        Layout.preferredHeight: Math.round(64 * widgetScale)
        Layout.alignment: Qt.AlignVCenter

        NIcon {
          anchors.centerIn: parent
          icon: weatherReady ? WeatherUi.weatherSymbolFromCode(currentWeatherCode, weatherData.current_weather.is_day) : (root.locationConfigured ? "weather-cloud-off" : "map-pin-off")
          pointSize: Math.round(Style.fontSizeXXXL * 2 * widgetScale)
          color: weatherReady ? Colors.mPrimary : Colors.mOnSurfaceVariant
        }
      }

      NText {
        text: weatherReady ? `${currentTemp}°${tempUnit}` : "--"
        pointSize: Math.round(Style.fontSizeXXXL * widgetScale)
        font.weight: Style.fontWeightSemiBold
        color: Colors.mOnSurface
      }

      ColumnLayout {
        Layout.fillWidth: true
        spacing: Math.round(Style.marginXXS * widgetScale)
        Layout.alignment: Qt.AlignVCenter

        NText {
          Layout.fillWidth: true
          text: locationName || I18n.tr("common.weather-no-location")
          pointSize: Math.round(Style.fontSizeS * widgetScale)
          font.weight: Style.fontWeightRegular
          color: Colors.mOnSurfaceVariant
          elide: Text.ElideRight
          maximumLineCount: 1
          visible: !Settings.data.location.hideWeatherCityName
        }

        RowLayout {
          spacing: Math.round(Style.marginXS * widgetScale)
          visible: weatherReady && todayMax > 0 && todayMin > 0

          NText {
            text: "H:"
            pointSize: Math.round(Style.fontSizeXS * widgetScale)
            color: Colors.mOnSurfaceVariant
          }
          NText {
            text: `${todayMax}°`
            pointSize: Math.round(Style.fontSizeXS * widgetScale)
            color: Colors.mOnSurface
          }

          NText {
            text: "•"
            pointSize: Math.round(Style.fontSizeXXS * widgetScale)
            color: Colors.mOnSurfaceVariant
            opacity: 0.5
          }

          NText {
            text: "L:"
            pointSize: Math.round(Style.fontSizeXS * widgetScale)
            color: Colors.mOnSurfaceVariant
          }
          NText {
            text: `${todayMin}°`
            pointSize: Math.round(Style.fontSizeXS * widgetScale)
            color: Colors.mOnSurfaceVariant
          }
        }
      }
    }
  }
}

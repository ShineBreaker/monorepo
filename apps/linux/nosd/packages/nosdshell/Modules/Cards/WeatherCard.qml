import Nosd.Core 1.0
import QtQuick
import QtQuick.Effects
import QtQuick.Layouts
import Quickshell
import qs.Commons
import qs.Services.Location
import qs.Widgets

// Weather overview card (live data from nosd-daemon weather.state)
NBox {
  id: root

  property int forecastDays: 6
  property bool showLocation: true
  property bool showEffects: Settings.data.location.weatherShowEffects
  readonly property var weatherState: NosdCore.topic("weather.state").data
  readonly property var weather: {
    NosdCore.topic("weather.state").rev;
    const w = root.weatherState.weather;
    return (w !== undefined && w !== null) ? w : null;
  }
  readonly property bool locationConfigured: Settings.data.location.name !== "" || Settings.data.location.autoLocate
  readonly property bool weatherReady: Settings.data.location.weatherEnabled && root.weather !== null

  NosdSubscription {
    topics: ["weather.state"]
    active: root.visible
  }

  // Test mode: set to "clear_day", "clear_night", "rain", "snow", "cloud" or "fog"
  property string testEffects: ""

  // Weather condition detection
  readonly property int currentWeatherCode: weatherReady ? root.weather.current_weather.weathercode : 0
  readonly property bool isDayTime: weatherReady ? root.weather.current_weather.is_day : true
  readonly property bool isRaining: testEffects === "rain" || (testEffects === "" && ((currentWeatherCode >= 51 && currentWeatherCode <= 67) || (currentWeatherCode >= 80 && currentWeatherCode <= 82)))
  readonly property bool isSnowing: testEffects === "snow" || (testEffects === "" && ((currentWeatherCode >= 71 && currentWeatherCode <= 77) || (currentWeatherCode >= 85 && currentWeatherCode <= 86)))
  readonly property bool isCloudy: testEffects === "cloud" || (testEffects === "" && (currentWeatherCode === 3))
  readonly property bool isFoggy: testEffects === "fog" || (testEffects === "" && (currentWeatherCode >= 40 && currentWeatherCode <= 49))
  readonly property bool isClearDay: testEffects === "clear_day" || (testEffects === "" && (currentWeatherCode === 0 && isDayTime))
  readonly property bool isClearNight: testEffects === "clear_night" || (testEffects === "" && (currentWeatherCode === 0 && !isDayTime))

  visible: Settings.data.location.weatherEnabled
  implicitHeight: Math.max(80 * Style.uiScaleRatio, content.implicitHeight + Style.margin2M)

  // Weather effect layer (rain/snow)
  Loader {
    id: weatherEffectLoader
    anchors.fill: parent
    // Effective visibility (Item.visible is true only while the item and all
    // its ancestors are shown): the control centre is instantiated at startup
    // with keepContentAlive, so a hidden card used to keep the shader's
    // infinite shaderTime animation and its ShaderEffectSource alive for the
    // whole session — 60 Hz of animation ticks and scene-graph updates for a
    // surface nobody was looking at. Dropping the Loader while hidden also
    // skips building the ShaderEffect at all.
    active: root.visible && root.showEffects && (root.isRaining || root.isSnowing || root.isCloudy || root.isFoggy || root.isClearDay || root.isClearNight)

    sourceComponent: Item {
      anchors.fill: parent

      // Animated time for shaders
      property real shaderTime: 0
      NAnim on shaderTime {
        running: !Style.reduceMotion
        loops: Animation.Infinite
        from: 0
        to: root.isSnowing ? 900 : 3000
        duration: Style.ambientShaderPeriod
        curve: "linear"
      }

      ShaderEffect {
        id: weatherEffect
        anchors.fill: parent
        // Rain matches content margins, everything else fills the box
        anchors.margins: root.isRaining ? Style.marginM : root.border.width

        property var source: ShaderEffectSource {
          sourceItem: content
          hideSource: root.isRaining // Only hide for rain (distortion), show for snow
        }

        // Limit update rate to avoid using too much processing power
        property real time: parent.shaderTime - (parent.shaderTime % (1 / (root.isRaining ? 3 : root.isSnowing ? 6 : 2)))
        property real itemWidth: weatherEffect.width
        property real itemHeight: weatherEffect.height
        property color bgColor: root.color
        property real cornerRadius: root.isRaining ? 0 : (root.radius - root.border.width)
        property real alternative: root.isFoggy

        fragmentShader: {
          let shaderName;
          if (root.isSnowing)
            shaderName = "weather_snow";
          else if (root.isRaining)
            shaderName = "weather_rain";
          else if (root.isCloudy || root.isFoggy)
            shaderName = "weather_cloud";
          else if (root.isClearDay)
            shaderName = "weather_sun";
          else if (root.isClearNight)
            shaderName = "weather_stars";
          else
            shaderName = "";

          return Qt.resolvedUrl(Quickshell.shellDir + "/Shaders/qsb/" + shaderName + ".frag.qsb");
        }
      }
    }
  }

  ColumnLayout {
    id: content
    anchors.fill: parent
    anchors.margins: Style.marginM
    spacing: Style.marginM
    clip: true

    RowLayout {
      visible: weatherReady
      Layout.fillWidth: true
      spacing: Style.marginS

      Item {
        Layout.preferredWidth: Style.marginXXS
      }

      RowLayout {
        spacing: Style.marginL
        Layout.fillWidth: true

        Item {
          Layout.preferredWidth: mainWeatherIconSide
          Layout.preferredHeight: mainWeatherIconSide
          Layout.alignment: Qt.AlignVCenter
          readonly property int mainWeatherIconSide: Math.round(Style.fontSizeXXXL * 1.75 * 1.25 * Style.uiScaleRatio)

          NIcon {
            anchors.centerIn: parent
            icon: weatherReady ? WeatherUi.weatherSymbolFromCode(root.weather.current_weather.weathercode, root.isDayTime) : ""
            pointSize: Style.fontSizeXXXL * 1.75
            color: Colors.mPrimary
          }
        }

        ColumnLayout {
          spacing: Style.marginXXS
          NText {
            text: {
              // Ensure the name is not too long if one had to specify the country
              const chunks = Settings.data.location.name.split(",");
              return chunks[0];
            }
            pointSize: Style.fontSizeL
            font.weight: Style.fontWeightBold
            visible: showLocation && !Settings.data.location.hideWeatherCityName
          }

          RowLayout {
            NText {
              text: {
                if (!weatherReady)
                  return "";
                var temp = root.weather.current_weather.temperature;
                var suffix = "C";
                if (Settings.data.location.useFahrenheit) {
                  temp = WeatherUi.celsiusToFahrenheit(temp);
                  var suffix = "F";
                }
                temp = Math.round(temp);
                return `${temp}°${suffix}`;
              }
              pointSize: showLocation ? Style.fontSizeXL : Style.fontSizeXL * 1.6
              font.weight: Style.fontWeightBold
            }

            NText {
              text: weatherReady ? `(${root.weather.timezone_abbreviation})` : ""
              pointSize: Style.fontSizeXS
              color: Colors.mOnSurfaceVariant
              visible: root.weather !== null && showLocation && !Settings.data.location.hideWeatherTimezone
            }
          }
        }
      }
    }

    NDivider {
      visible: weatherReady
      Layout.fillWidth: true
    }

    RowLayout {
      visible: weatherReady
      Layout.fillWidth: true
      Layout.alignment: Qt.AlignVCenter
      spacing: Style.marginM

      Repeater {
        model: weatherReady ? Math.min(root.forecastDays, root.weather.daily.time.length) : 0
        delegate: ColumnLayout {
          Layout.fillWidth: true
          spacing: Style.marginXS
          Item {
            Layout.fillWidth: true
          }
          NText {
            Layout.alignment: Qt.AlignVCenter | Qt.AlignHCenter
            text: {
              var weatherDate = new Date(root.weather.daily.time[index].replace(/-/g, "/"));
              return I18n.locale.toString(weatherDate, "ddd");
            }
            color: Colors.mOnSurface
          }
          Item {
            Layout.preferredWidth: forecastWeatherIconSide
            Layout.preferredHeight: forecastWeatherIconSide
            Layout.alignment: Qt.AlignVCenter | Qt.AlignHCenter
            readonly property int forecastWeatherIconSide: Math.round(Style.fontSizeXXL * 1.6 * 1.25 * Style.uiScaleRatio)

            NIcon {
              anchors.centerIn: parent
              icon: WeatherUi.weatherSymbolFromCode(root.weather.daily.weathercode[index], root.isDayTime)
              pointSize: Style.fontSizeXXL * 1.6
              color: Colors.mPrimary
            }
          }
          NText {
            Layout.alignment: Qt.AlignHCenter
            text: {
              var max = root.weather.daily.temperature_2m_max[index];
              var min = root.weather.daily.temperature_2m_min[index];
              if (Settings.data.location.useFahrenheit) {
                max = WeatherUi.celsiusToFahrenheit(max);
                min = WeatherUi.celsiusToFahrenheit(min);
              }
              max = Math.round(max);
              min = Math.round(min);
              return `${max}°/${min}°`;
            }
            pointSize: Style.fontSizeXS
            color: Colors.mOnSurfaceVariant
          }
        }
      }
    }

    ColumnLayout {
      visible: !weatherReady
      Layout.alignment: Qt.AlignCenter
      spacing: Style.marginS

      NBusyIndicator {
        Layout.alignment: Qt.AlignCenter
        visible: root.locationConfigured
      }

      NText {
        visible: !root.locationConfigured
        Layout.alignment: Qt.AlignCenter
        text: I18n.tr("common.weather-no-location")
        pointSize: Style.fontSizeS
        color: Colors.mOnSurfaceVariant
      }
    }
  }
}

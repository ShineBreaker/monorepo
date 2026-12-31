import Nosd.Core 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import qs.Commons
import qs.Services.Location
import qs.Widgets

// Calendar header with date, month/year, location, and clock
Rectangle {
  id: root
  Layout.fillWidth: true
  Layout.minimumHeight: (60 * Style.uiScaleRatio) + Style.margin2M
  Layout.preferredHeight: (60 * Style.uiScaleRatio) + Style.margin2M
  implicitHeight: (60 * Style.uiScaleRatio) + Style.margin2M
  radius: Style.radiusWindow
  color: Colors.mPrimary

  // Internal state
  readonly property var now: Time.now
  readonly property var weatherState: NosdCore.topic("weather.state").data
  readonly property bool locationConfigured: Settings.data.location.name !== "" || Settings.data.location.autoLocate
  readonly property var weatherData: {
    const w = root.weatherState.weather;
    return (w !== undefined && w !== null) ? w : null;
  }
  readonly property bool weatherReady: Settings.data.location.weatherEnabled && root.weatherData !== null

  NosdSubscription {
    topics: ["weather.state"]
    active: root.visible
  }

  // Expose current month/year for potential synchronization with CalendarMonthCard
  readonly property int currentMonth: now.getMonth()
  readonly property int currentYear: now.getFullYear()

  ColumnLayout {
    id: capsuleColumn
    anchors.top: parent.top
    anchors.left: parent.left
    anchors.bottom: parent.bottom
    anchors.topMargin: Style.marginM
    anchors.bottomMargin: Style.marginM
    anchors.rightMargin: clockLoader.width + Style.margin2XL
    anchors.leftMargin: Style.marginXL
    spacing: 0

    // Combined layout for date, month year, location and time-zone
    RowLayout {
      Layout.fillWidth: true
      height: 60 * Style.uiScaleRatio
      clip: true
      spacing: Style.marginS

      // Today day number
      NText {
        Layout.preferredWidth: implicitWidth
        elide: Text.ElideNone
        clip: true
        Layout.alignment: Qt.AlignVCenter | Qt.AlignLeft
        text: root.now.getDate()
        pointSize: Style.fontSizeXXXL * 1.5
        font.weight: Style.fontWeightBold
        color: Colors.mOnPrimary
      }

      // Month, year, location
      ColumnLayout {
        Layout.fillWidth: true
        Layout.alignment: Qt.AlignVCenter | Qt.AlignLeft
        Layout.bottomMargin: Style.marginXXS
        Layout.topMargin: -Style.marginXXS
        spacing: -Style.marginXS

        RowLayout {
          spacing: Style.marginS

          NText {
            text: Time.formatMonthYear(new Date(root.currentYear, root.currentMonth, 1))
            pointSize: Style.fontSizeXL * 1.1
            font.weight: Style.fontWeightBold
            color: Colors.mOnPrimary
            Layout.alignment: Qt.AlignBaseline
            elide: Text.ElideRight
          }
        }

        RowLayout {
          spacing: 0

          NText {
            text: {
              if (!Settings.data.location.weatherEnabled)
                return "";
              if (!root.locationConfigured)
                return I18n.tr("common.weather-no-location");
              if (!root.weatherReady)
                return I18n.tr("common.weather-loading");
              if (Settings.data.location.hideWeatherCityName)
                return "";
              const chunks = Settings.data.location.name.split(",");
              return chunks[0];
            }
            pointSize: Style.fontSizeM
            color: Colors.mOnPrimary
            Layout.maximumWidth: Style.weatherCityNameMaxWidth
            elide: Text.ElideRight
          }

          NText {
            text: root.weatherReady && !Settings.data.location.hideWeatherTimezone ? `${Settings.data.location.hideWeatherCityName ? "" : " "}(${root.weatherData.timezone_abbreviation})` : ""
            pointSize: Style.fontSizeXS
            color: Qt.alpha(Colors.mOnPrimary, 0.7)
          }
        }
      }

      // Spacer
      Item {
        Layout.fillWidth: true
      }
    }
  }

  // Analog/Digital clock
  NClock {
    id: clockLoader
    anchors.right: parent.right
    anchors.rightMargin: Style.marginXL
    anchors.verticalCenter: parent.verticalCenter
    clockStyle: Settings.data.location.analogClockInCalendar ? "analog" : "digital"
    progressColor: Colors.mOnPrimary
    Layout.alignment: Qt.AlignVCenter
    now: root.now
  }
}

pragma Singleton

import QtQuick
import Quickshell
import qs.Commons

// 天气展示纯函数：图标名、描述文案与温度换算。数据与状态由
// NosdCore.topic("weather.state") 提供。
Singleton {
  id: root

  function weatherSymbolFromCode(code, isDay) {
    const day = isDay !== false;
    if (code === 0)
      return day ? "weather-sun" : "weather-moon";
    if (code === 1 || code === 2)
      return day ? "weather-cloud-sun" : "weather-moon-stars";
    if (code === 3)
      return "weather-cloud";
    if (code >= 45 && code <= 48)
      return "weather-cloud-haze";
    if (code >= 51 && code <= 67)
      return "weather-cloud-rain";
    if (code >= 80 && code <= 82)
      return "weather-cloud-rain";
    if ((code >= 71 && code <= 77) || (code >= 85 && code <= 86))
      return "weather-cloud-snow";
    if (code >= 95 && code <= 99)
      return "weather-cloud-lightning";
    return "weather-cloud";
  }

  function weatherDescriptionFromCode(code) {
    if (code === 0)
      return I18n.tr("weather.clear-sky");
    if (code === 1)
      return I18n.tr("weather.mainly-clear");
    if (code === 2)
      return I18n.tr("weather.partly-cloudy");
    if (code === 3)
      return I18n.tr("weather.overcast");
    if (code === 45 || code === 48)
      return I18n.tr("weather.fog");
    if (code >= 51 && code <= 67)
      return I18n.tr("weather.drizzle");
    if (code >= 71 && code <= 77)
      return I18n.tr("weather.snow");
    if (code >= 80 && code <= 82)
      return I18n.tr("weather.rain-showers");
    if (code >= 95 && code <= 99)
      return I18n.tr("weather.thunderstorm");
    return I18n.tr("common.unknown");
  }

  function celsiusToFahrenheit(celsius) {
    return 32 + celsius * 1.8;
  }
}

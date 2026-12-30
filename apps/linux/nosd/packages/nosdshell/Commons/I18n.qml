pragma Singleton

import Nosd.Core 1.0
import QtQuick
import Quickshell
import qs.Commons

Singleton {
  id: root

  property bool isLoaded: false
  property string langCode: ""
  property var locale: Qt.locale()
  property string systemDetectedLangCode: ""
  property string fullLocaleCode: "" // Preserves regional locale variants
  property var translations: ({})
  property var fallbackTranslations: ({})

  // Static list of available translations — keep in sync with
  // AVAILABLE_LANGUAGES in rust/crates/nosd-daemon/src/config/i18n.rs.
  property var availableLanguages: ["en", "en-GB", "cs", "de", "es", "fr", "hu", "it", "ja", "ko-KR", "ku", "nl", "nn-HN", "nn-NO", "pl", "pt", "ru", "sv", "tr", "uk-UA", "vi", "zh-CN", "zh-TW"]

  // Default date format per language (used by lock screen, etc.)
  readonly property var dateFormats: ({
                                        "cs": "dddd d. MMMM",
                                        "de": "dddd, d. MMMM",
                                        "en": "dddd, MMMM d",
                                        "es": "dddd, d 'de' MMMM",
                                        "fr": "dddd d MMMM",
                                        "hu": "MMMM d., dddd",
                                        "it": "dddd d MMMM",
                                        "ja": "yyyy年M月d日 dddd",
                                        "ko": "yyyy년 M월 d일 dddd",
                                        "ku": "dddd, dê MMMM",
                                        "nl": "dddd d MMMM",
                                        "nn": "dddd d. MMMM",
                                        "pl": "dddd, d MMMM",
                                        "pt": "dddd d 'de' MMMM",
                                        "ro": "dddd, d MMMM",
                                        "ru": "dddd, d MMMM",
                                        "sv": "dddd d MMMM",
                                        "tr": "dddd, d MMMM",
                                        "uk": "dddd, d MMMM",
                                        "vi": "dddd d 'tháng' M",
                                        "zh": "yyyy年M月d日 dddd"
                                      })

  // Signals for reactive updates
  signal languageChanged(string newLanguage)
  signal translationsLoaded

  NosdSubscription {
    topics: ["i18n.state"]
    active: true
  }

  Connections {
    target: NosdCore.topic("i18n.state")
    function onRevChanged() {
      // revChanged fires before applySnapshot fills `data`; defer to the next
      // event-loop turn so `loaded`/`translations` are populated.
      Qt.callLater(root._applyDaemonState);
    }
  }

  // Correct language when settings finish loading from disk (or user changes it)
  Connections {
    target: Settings.data.general
    function onLanguageChanged() {
      var userLang = Settings.data.general.language;
      if (userLang !== "" && userLang !== root.langCode && availableLanguages.includes(userLang)) {
        Logger.i("I18n", `Applying user language preference: "${userLang}"`);
        setLanguage(userLang);
      } else if (userLang === "" && root.systemDetectedLangCode !== "" && root.systemDetectedLangCode !== root.langCode) {
        Logger.i("I18n", `Language reset to default, reverting to system language: "${root.systemDetectedLangCode}"`);
        setLanguage(root.systemDetectedLangCode);
      }
    }
  }

  Component.onCompleted: {
    Logger.i("I18n", "Service started");

    var lang = determineFastLanguage();
    systemDetectedLangCode = lang.code;
    Logger.i("I18n", `Waiting for nosd-daemon i18n state (system language: "${lang.code}")`);
    // The snapshot may already be cached in the daemon when the bridge connects.
    _applyDaemonState();
  }

  // Sync language and dictionaries from the daemon's i18n.state topic.
  function _applyDaemonState() {
    const state = NosdCore.topic("i18n.state").data;
    if (!state || state.loaded !== true) {
      return;
    }

    const nextLang = state.langCode || "";
    const nextFull = state.fullLocaleCode || nextLang;
    translations = state.translations || ({});
    fallbackTranslations = state.fallbackTranslations || ({});
    langCode = nextLang;
    fullLocaleCode = nextFull;
    locale = Qt.locale(nextFull);

    if (!isLoaded) {
      isLoaded = true;
      Logger.i("I18n", `Loaded translations for "${langCode}" from nosd-daemon`);
      translationsLoaded();

      // 用户语言偏好若已从配置加载且与 daemon 当前语言不同，立刻同步。
      const userLang = Settings.data.general.language;
      if (userLang !== "" && userLang !== langCode && availableLanguages.includes(userLang)) {
        Logger.i("I18n", `Applying user language preference: "${userLang}"`);
        setLanguage(userLang);
      }
    }
  }

  // Strip 4-letter script subtag from a BCP 47 tag (e.g. "fr-Latn-FR" → "fr-FR")
  function stripScript(tag) {
    var parts = tag.split("-");
    var result = [];
    for (var i = 0; i < parts.length; i++) {
      if (parts[i].length === 4 && /^[A-Za-z]{4}$/.test(parts[i])) {
        continue;
      }
      result.push(parts[i]);
    }
    return result.join("-");
  }

  // Determine the best language match against availableLanguages
  function determineFastLanguage() {
    // User preference from Settings (defaults to "" if not yet loaded from disk)
    var userLang = Settings.data.general.language;
    if (userLang !== "" && availableLanguages.includes(userLang)) {
      return {
        code: userLang,
        fullLocale: userLang
      };
    }

    // Match system locale against available translations
    for (var i = 0; i < Qt.locale().uiLanguages.length; i++) {
      var fullLang = Qt.locale().uiLanguages[i];

      // Exact match (e.g. "zh-CN")
      if (availableLanguages.includes(fullLang)) {
        return {
          code: fullLang,
          fullLocale: fullLang
        };
      }

      // Script-stripped match (e.g. "zh-Hans-CN" → "zh-CN")
      var stripped = stripScript(fullLang);
      if (stripped !== fullLang && availableLanguages.includes(stripped)) {
        return {
          code: stripped,
          fullLocale: fullLang
        };
      }

      // Language-only match (e.g. "fr-FR" → "fr")
      var short_ = fullLang.substring(0, 2);
      if (availableLanguages.includes(short_)) {
        return {
          code: short_,
          fullLocale: fullLang
        };
      }
    }

    return {
      code: "en",
      fullLocale: "en"
    };
  }

  function dateFormat() {
    var lang = langCode.split("-")[0];
    return dateFormats[lang] || "dddd, d MMMM";
  }

  // -------------------------------------------
  function setLanguage(newLangCode, fullLocale) {
    if (typeof fullLocale === "undefined") {
      fullLocale = newLangCode;
    }

    if (newLangCode !== langCode && availableLanguages.includes(newLangCode)) {
      langCode = newLangCode;
      fullLocaleCode = fullLocale;
      locale = Qt.locale(fullLocale);
      Logger.i("I18n", `Language set to "${langCode}" with locale "${fullLocale}"`);
      languageChanged(langCode);
      NosdCore.call("i18n.set_language", {
        "language": newLangCode,
        "fullLocale": fullLocale
      });
    } else if (!availableLanguages.includes(newLangCode)) {
      Logger.w("I18n", `Language "${newLangCode}" is not available`);
    }
  }

  // Check if a translation exists
  function hasTranslation(key) {
    if (!isLoaded)
      return false;

    const keys = key.split(".");
    var value = translations;

    for (var i = 0; i < keys.length; i++) {
      if (value && typeof value === "object" && keys[i] in value) {
        value = value[keys[i]];
      } else {
        return false;
      }
    }

    return typeof value === "string";
  }

  // -------------------------------------------
  // Get all translation keys (useful for debugging)
  function getAllKeys(obj, prefix) {
    if (typeof obj === "undefined")
      obj = translations;
    if (typeof prefix === "undefined")
      prefix = "";

    var keys = [];
    for (var key in (obj || {})) {
      const value = obj[key];
      const fullKey = prefix ? `${prefix}.${key}` : key;
      if (typeof value === "object" && value !== null) {
        keys = keys.concat(getAllKeys(value, fullKey));
      } else if (typeof value === "string") {
        keys.push(fullKey);
      }
    }
    return keys;
  }

  // -------------------------------------------
  // Reload translations (useful for development)
  function reload() {
    Logger.d("I18n", "Reloading translations via nosd-daemon");
    NosdCore.call("i18n.reload", {});
  }

  // -------------------------------------------
  // Main translation function
  function tr(key, interpolations) {
    if (typeof interpolations === "undefined")
      interpolations = {};

    if (!isLoaded) {
      //Logger.d("I18n", "Translations not loaded yet")
      return key;
    }

    // Navigate nested keys (e.g., "menu.file.open")
    const keys = key.split(".");

    // Look-up translation in the active language
    var value = translations;
    var notFound = false;
    for (var i = 0; i < keys.length; i++) {
      if (value && typeof value === "object" && keys[i] in value) {
        value = value[keys[i]];
      } else {
        Logger.d("I18n", `Translation key "${key}" not found at part "${keys[i]}"`);
        Logger.d("I18n", `Available keys: ${Object.keys(value || {}).join(", ")}`);
        notFound = true;
        break;
      }
    }

    // Fallback to english if not found
    if (notFound && availableLanguages.includes("en") && langCode !== "en") {
      value = fallbackTranslations;
      for (var i = 0; i < keys.length; i++) {
        if (value && typeof value === "object" && keys[i] in value) {
          value = value[keys[i]];
        } else {
          // Indicate this key does not even exists in the english fallback
          return `!!${key}!!`;
        }
      }
    } else if (notFound) {
      // No fallback available
      return `!!${key}!!`;
    }

    if (typeof value !== "string") {
      Logger.d("I18n", `Translation key "${key}" is not a string`);
      return key;
    }

    // Handle interpolations (e.g., "Hello {name}!")
    var result = value;
    for (var placeholder in interpolations) {
      const regex = new RegExp(`\\{${placeholder}\\}`, "g");
      result = result.replace(regex, interpolations[placeholder]);
    }

    return result;
  }

  // -------------------------------------------
  // Plural translation function
  function trp(key, count, interpolations) {
    if (typeof interpolations === "undefined") {
      interpolations = {};
    }

    // Use key for singular, key-plural for plural
    const realKey = count === 1 ? key : `${key}-plural`;

    // Merge interpolations with count
    var finalInterpolations = {
      "count": count
    };
    for (var prop in interpolations) {
      finalInterpolations[prop] = interpolations[prop];
    }

    return tr(realKey, finalInterpolations);
  }
}

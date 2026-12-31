pragma Singleton

import Nosd.Core 1.0
import QtQuick
import Quickshell
import Quickshell.Io
import "../Helpers/QtObj2JS.js" as QtObj2JS
import qs.Commons
import qs.Modules.OSD
import qs.Services.UI

Singleton {
  id: root

  property bool isLoaded: false
  property bool reloadSettings: false
  property bool directoriesCreated: false
  property bool shouldOpenSetupWizard: false
  property bool isFreshInstall: false
  // Set when a corrupt settings.json was backed up and recovery rewrote it
  // with defaults. Consumed by the ENOENT branch of onLoadFailed to skip the
  // setup wizard: this user already has a config (parked in the backup).
  property bool recoveredFromCorruptSettings: false
  // End of the self-write suppression window (ms epoch, see saveImmediate):
  // file changes landing inside the window are the watcher echo of our own
  // writeAdapter and must not trigger a full external reload.
  property real suppressExternalReloadUntil: 0
  // 启动迁移状态机：等待 Rust daemon 完成 settings.json 迁移，期间忽略外部热重载；
  // 迁移没完成（失败、超时）或配置来自更高版本时进入只读：不升级 settingsVersion，
  // 也不允许任何保存写回磁盘，旧配置原样留在文件里。
  property bool _migrationPending: false
  // 版本低于本 shell 且迁移尚未完成：daemon 连接/重连后重试迁移。
  property bool _migrationNeeded: false
  property bool _configReadOnly: false
  property bool _readOnlySaveNotified: false

  /*
  Shell directories.
  - Default config directory: ~/.config/nosdshell
  - Default cache directory: ~/.cache/nosdshell
  */
  readonly property alias data: adapter  // Used to access via Settings.data.xxx.yyy
  readonly property int settingsVersion: 87
  // Effective debug flag: NOSD_DEBUG=1 forces it on before the settings file
  // is readable (boot forensics); the persisted toggle is the runtime switch.
  readonly property bool envDebug: Quickshell.env("NOSD_DEBUG") === "1"
  property bool isDebug: envDebug || adapter.debug.enabled
  readonly property string shellName: "nosdshell"
  readonly property string configDir: ensureTrailingSlash(Quickshell.env("NOSD_CONFIG_DIR") || (Quickshell.env("XDG_CONFIG_HOME") || Quickshell.env("HOME") + "/.config") + "/" + shellName + "/")
  readonly property string cacheDir: ensureTrailingSlash(Quickshell.env("NOSD_CACHE_DIR") || (Quickshell.env("XDG_CACHE_HOME") || Quickshell.env("HOME") + "/.cache") + "/" + shellName + "/")

  readonly property string settingsFile: Quickshell.env("NOSD_SETTINGS_FILE") || (configDir + "settings.json")
  readonly property string defaultAvatar: Quickshell.env("HOME") + "/.face"
  // DDE ships a default face for accounts without ~/.face (gxde-session-ui/session-widgets/userinfo.cpp:259)
  readonly property string ddeDefaultAvatar: Quickshell.shellDir + "/Assets/DDE/gxde-session-ui/widgets/img/default_avatar.png"
  readonly property string defaultVideosDirectory: Quickshell.env("HOME") + "/Videos"
  readonly property string defaultWallpapersDirectory: Quickshell.env("HOME") + "/Pictures/Wallpapers"

  signal settingsLoaded
  signal settingsSaved
  signal settingsReloaded

  // Debounce external reload requests (file watcher + directory watcher)
  // so atomic replacements only trigger one reload.
  Timer {
    id: externalReloadTimer
    running: false
    interval: 200
    onTriggered: {
      if (Date.now() < root.suppressExternalReloadUntil) {
        // Watcher echo of our own write: the file on disk already matches
        // the adapter, a reload would only re-parse what we just wrote.
        // Fails open: if a slow filesystem delivers the echo after the
        // window expires we just get one redundant reload, never a lost one
        // (a real external change inside the window is caught by the next
        // file change). The fresh-install write in onLoadFailed never opens
        // this window on purpose: its reload is the only path that reaches
        // onLoaded and completes the isLoaded gate (quickshell emits
        // saved/saveFailed on write, never loaded).
        Logger.d("Settings", "Skipping reload, change is the echo of our own write");
        return;
      }
      if (settingsFileView.path !== "") {
        Logger.d("Settings", "Reloading settings after external change detection");
        reloadSettings = true;
        settingsFileView.reload();
      }
    }
  }

  function scheduleExternalReload() {
    if (!directoriesCreated || settingsFileView.path === "") {
      return;
    }
    externalReloadTimer.restart();
  }

  NosdSubscription {
    topics: ["config.state"]
    active: true
  }

  // 等待 daemon 就绪再发起启动迁移的兜底轮询：最多等 5 秒，超时按现有文件加载。
  Timer {
    id: migrationWaitTimer
    interval: 100
    repeat: true
    property int elapsedMs: 0
    onTriggered: {
      if (!root._migrationPending) {
        stop();
        return;
      }
      if (NosdCore.connected) {
        stop();
        root._runDaemonMigration();
        return;
      }
      elapsedMs += interval;
      if (elapsedMs >= 5000) {
        stop();
        root._failMigration("timed out waiting for nosd-daemon");
      }
    }
  }

  // daemon 的 config.state 变化驱动外部热重载（自写由抑制窗口过滤）。
  Connections {
    target: NosdCore.topic("config.state")
    function onRevChanged() {
      if (!root.isLoaded || root._migrationPending) {
        return;
      }
      if (Date.now() < root.suppressExternalReloadUntil) {
        Logger.d("Settings", "Skipping reload, config.state change is the echo of our own write");
        return;
      }
      root.scheduleExternalReload();
    }
  }

  // daemon 连接/重连：迁移没做完的配置重试迁移。断连期间的保存已经由
  // FileView 本地写盘（见 saveImmediate），不需要重连后补发。
  Connections {
    target: NosdCore
    function onConnectedChanged() {
      if (!NosdCore.connected) {
        return;
      }
      if (root._migrationNeeded && !root._migrationPending) {
        root._startMigrationInDaemon();
      }
    }
  }

  // Ensure directories exist before FileView tries to read files.
  // The flag flips only after mkdir really finishes: binding a FileView
  // path (or directory watch) to a not-yet-existing directory leaves the
  // load hanging forever with no onLoaded/onLoadFailed, stalling boot.
  Process {
    id: mkdirProcess
    command: ["sh", "-c", "mkdir -p \"" + configDir + "\" \"" + cacheDir + "\""]
    running: true
    onExited: root.directoriesCreated = true
  }

  // Rename a corrupt settings.json out of the way before any adapter write
  // can overwrite it (see handleCorruptSettings). On success the reload
  // below hits the ENOENT branch of onLoadFailed and reuses the whole
  // fresh-install path; on failure we keep the corrupt file untouched and
  // open the shell on in-memory defaults.
  Process {
    id: corruptBackupProcess
    command: []
    running: false
    onExited: function (exitCode, exitStatus) {
      if (exitCode === 0) {
        Logger.i("Settings", "Corrupt settings backed up, restarting load as fresh install");
        settingsFileView.reload();
      } else {
        Logger.e("Settings", "Backup of corrupt settings failed (exit " + exitCode + "), keeping the file and starting with in-memory defaults");
        startWithInMemoryDefaults();
      }
    }
  }

  // -----------------------------------------------------
  // -----------------------------------------------------
  Component.onCompleted: {
    // This should only be activated once when the settings structure has changed
    // Then it should be commented out again, regular users don't need to generate
    // default settings on every start
    if (isDebug) {
      generateDefaultSettings();
      generateWidgetDefaultSettings();
    }

    // Patch-in the local default, resolved to user's home
    adapter.general.avatarImage = defaultAvatar;
    adapter.wallpaper.directory = defaultWallpapersDirectory;
    adapter.ui.fontDefault = "Noto Sans";
    adapter.ui.fontFixed = "monospace";

    // Set the adapter to the settingsFileView to trigger the real settings load
    settingsFileView.adapter = adapter;
  }

  // Don't write settings to disk immediately
  // This avoid excessive IO when a variable changes rapidly (ex: sliders)
  Timer {
    id: saveTimer
    running: false
    interval: 500
    onTriggered: {
      root.saveImmediate();
    }
  }

  FileView {
    id: settingsFileView
    path: directoriesCreated ? settingsFile : ""
    printErrors: false
    watchChanges: true
    onAdapterUpdated: saveTimer.start()

    // daemon 断连时的本地写回报：只有 FileView 真的写完才发 settingsSaved，
    // 失败按保存失败提示，绝不提前报成功。
    onSaved: root._onLocalWriteDone()
    onSaveFailed: function (error) {
      root.notifySaveFailed("settings.json write failed (" + FileViewError.toString(error) + ")");
    }

    onFileChanged: scheduleExternalReload()

    // Trigger initial load when path changes from empty to actual path
    onPathChanged: {
      if (path !== "") {
        reload();
      }
    }
    onLoaded: function () {
      if (root._migrationPending) {
        return;
      }
      // Load raw JSON for migrations (adapter doesn't expose removed properties)
      var rawJson = null;
      try {
        rawJson = JSON.parse(settingsFileView.text());
      } catch (e) {
        if (root.isLoaded) {
          // 已加载后的热重载读到无效内容：保持内存里的设置和磁盘上的文件，
          // 等下一次有效内容再重载。
          Logger.w("Settings", "Ignoring settings reload, file is not valid JSON (" + e + ")");
          return;
        }
        // quickshell reports a readable file as loaded regardless of its
        // content: on invalid JSON the adapter silently keeps all defaults
        // and the settingsVersion write below would overwrite the user's
        // file with them 500 ms later via saveTimer. Treat unparseable
        // content as corrupt: back the file up first, then restart the
        // load as a fresh install. Upstream has no such guard.
        handleCorruptSettings(e);
        return;
      }

      Logger.i("Settings", "Settings loaded");

      // Versioned migrations run in the Rust daemon (atomic persist). A normal
      // boot whose file is already at settingsVersion completes without waiting.
      // 已加载后的外部热重载同样要过版本门：更高或更低版本的内容都不能让
      // saveTimer 把 adapter 里的快照写回文件。
      const loadedVersion = (rawJson && typeof rawJson.settingsVersion === "number") ? rawJson.settingsVersion : 0;
      if (!root.isFreshInstall && rawJson && loadedVersion > settingsVersion) {
        // 配置来自比本 shell 更新的版本：只读运行，既不降级 settingsVersion 也不回写文件。
        root._enterReadOnly("settings.json is at v" + loadedVersion + ", newer than v" + settingsVersion);
        return;
      }
      if (!root.isFreshInstall && rawJson && loadedVersion < settingsVersion) {
        root._startMigrationInDaemon();
        return;
      }

      if (root.isLoaded) {
        root.reloadSettings = false;
        Logger.d("Settings", "Settings reloaded from external file change");
        root.settingsReloaded();
        return;
      }
      root._completeSettingsLoad();
    }
    onLoadFailed: function (error) {
      if (reloadSettings) {
        reloadSettings = false;
        return;
      }
      if (error.toString().includes("No such file") || error === 2) {
        // File doesn't exist, create it with default values.
        // No suppression window here on purpose: the watcher echo of this
        // write is the only thing that reaches onLoaded and completes the
        // isLoaded gate (quickshell never emits loaded from a write).
        root.isFreshInstall = true;
        writeAdapter();

        // We started without settings, we should open the setupWizard —
        // unless the file is missing because corruption recovery just
        // renamed it away; that user already has a config.
        root.shouldOpenSetupWizard = !root.recoveredFromCorruptSettings;
        return;
      }
      // Any other IO error (EACCES, EISDIR, filesystem failure): the file
      // exists but cannot be read, so writing defaults over it is neither
      // possible nor wanted. Upstream drops these errors silently, which
      // leaves isLoaded false forever and gates the whole shell off with no
      // log line. Open the shell on in-memory defaults instead; persistence
      // resumes once the underlying IO problem is fixed.
      Logger.e("Settings", "Settings file could not be read (" + error + "), starting with in-memory defaults");
      startWithInMemoryDefaults();
    }
  }

  // Watch parent config directory as a fallback for declarative setups where
  // settings.json may be replaced atomically (e.g., symlink/store-path swap).
  FileView {
    id: settingsDirWatcher
    path: directoriesCreated ? configDir : ""
    printErrors: false
    watchChanges: true
    onFileChanged: scheduleExternalReload()
  }

  // 断连期间的本地写走这里：它不带 adapter，写完成不会把 adapter 反序列化回
  // 刚写出的快照（FileViewAdapter::onDataChanged 会把写盘期间的修改抹掉）。
  FileView {
    id: offlineSettingsSink
    path: directoriesCreated ? settingsFile : ""
    printErrors: false
    onSaved: root._onLocalWriteDone()
    onSaveFailed: function (error) {
      root.notifySaveFailed("settings.json write failed (" + FileViewError.toString(error) + ")");
    }
  }

  // FileView to load default settings for comparison
  FileView {
    id: defaultSettingsFileView
    path: Quickshell.shellDir + "/Assets/settings-default.json"
    printErrors: false
    watchChanges: false
  }

  // Cached default settings object
  property var _defaultSettings: null

  // Load default settings when file is loaded
  Connections {
    target: defaultSettingsFileView
    function onLoaded() {
      try {
        root._defaultSettings = JSON.parse(defaultSettingsFileView.text());
      } catch (e) {
        Logger.w("Settings", "Failed to parse default settings file: " + e);
        root._defaultSettings = null;
      }
    }
  }

  JsonAdapter {
    id: adapter

    property int settingsVersion: 0

    // bar
    property JsonObject bar: JsonObject {
      // Optional status bar (DESIGN §3.7): fashion mode only — efficient mode
      // already renders the taskbar as its bar. Independent of dock.enabled.
      property bool enabled: false
      property string barType: "simple" // "simple" or "framed" (§3.13)
      // Floating is a modifier, not a form: the whole bar surface lifts off
      // the screen edges by marginVertical/marginHorizontal, in either
      // barType (DESIGN §3.13). Formerly a barType value — v81 migration.
      property bool floating: false
      // Status bar edge in fashion mode — independent of dock.position (§3.13).
      property string position: "top" // "top", "bottom", "left", or "right"
      // Status bar visibility per monitor; empty means all screens (§3.13).
      property list<string> monitors: []
      property string density: "default" // "compact", "default", "comfortable"
      property bool showOutline: false
      property bool showCapsule: true
      property real capsuleOpacity: 1.0
      property string capsuleColorKey: "none"
      property int widgetSpacing: 6
      property int contentPadding: 2
      property real fontScale: 1.0
      property bool enableExclusionZoneInset: true

      // Bar background opacity settings
      property real backgroundOpacity: 0.93
      property bool useSeparateOpacity: false

      // Floating bar settings
      property int marginVertical: 4
      property int marginHorizontal: 4

      // Framed bar settings
      property int frameThickness: 8
      property int frameRadius: 12

      // Bar outer corners (inverted/concave corners at bar edges when not floating)
      property bool outerCorners: true

      // Hide bar/panels when compositor overview is active
      property bool hideOnOverview: false

      // Auto-hide settings
      // displayMode is live again for the optional status bar (fashion mode);
      // in efficient mode getBarDisplayModeForScreen() maps dock.hideMode.
      // The screenOverride "displayMode" field still wins on both paths.
      property string displayMode: "always_visible"
      property int autoHideDelay: 500 // ms before hiding after mouse leaves
      property int autoShowDelay: 150 // ms before showing when mouse enters
      property bool showOnWorkspaceSwitch: true // show bar briefly on workspace switch

      // Widget configuration for modular bar system
      property JsonObject widgets
      widgets: JsonObject {
        property list<var> left: [
          {
            "id": "Launcher"
          },
          {
            "id": "Clock"
          },
          {
            "id": "SystemMonitor"
          },
          {
            "id": "ActiveWindow"
          },
          {
            "id": "MediaMini"
          }
        ]
        property list<var> center: [
          {
            "id": "Workspace"
          }
        ]
        property list<var> right: [
          {
            "id": "Tray"
          },
          {
            "id": "NotificationHistory"
          },
          {
            "id": "Battery"
          },
          {
            "id": "Volume"
          },
          {
            "id": "Brightness"
          },
          {
            "id": "ControlCenter"
          }
        ]
      }
      property string mouseWheelAction: "none"
      property bool reverseScroll: false
      property bool mouseWheelWrap: true
      property string middleClickAction: "none"
      property bool middleClickFollowMouse: false
      property string middleClickCommand: ""
      // Right-click on empty bar space — only the fashion-mode status bar
      // honors these; in efficient mode right-click is the DDE dock menu.
      property string rightClickAction: "controlCenter"
      property bool rightClickFollowMouse: true
      property string rightClickCommand: ""
      // Per-screen overrides for position and widgets
      // Format: [{ "name": "HDMI-1", "position": "left" }, { "name": "DP-1", "position": "bottom", "widgets": {...} }]
      property list<var> screenOverrides: []
    }

    // general
    property JsonObject general: JsonObject {
      property string avatarImage: ""
      property real dimmerOpacity: 0.35
      property bool showScreenCorners: false
      property bool forceBlackScreenCorners: false
      property real scaleRatio: 1.0
      property real radiusRatio: 1.0
      property real iRadiusRatio: 1.0
      property real screenRadiusRatio: 1.0
      property real animationSpeed: 1.0
      property bool animationDisabled: false
      property bool lockScreenAnimations: false
      property bool lockOnSuspend: true
      property bool enableLockScreenMediaControls: false
      property bool enableShadows: true
      property bool enableBlurBehind: true
      // DDE drop-shadow spec (§1.6): read through the Style tokens by
      // NDropShadow. No UI control by design — the offset is the spec, not
      // a preference; upstream keys kept, hand-edited JSON still applies.
      property int shadowOffsetX: 0
      property int shadowOffsetY: 2
      property real shadowStrength: 1.0
      property string language: ""
      property bool allowPanelsOnScreenWithoutBar: true
      property bool enableLockScreenCountdown: true
      property int lockScreenCountdownDuration: 10000
      property bool autoStartAuth: false
      property bool allowPasswordWithFprintd: false
      property bool passwordChars: false
      property list<string> lockScreenMonitors: [] // holds lock screen visibility per monitor
      property real lockScreenBlur: 1.0
      property real lockScreenTint: 0.0
      property JsonObject keybinds: JsonObject {
        property list<string> keyUp: ["Up"]
        property list<string> keyDown: ["Down"]
        property list<string> keyLeft: ["Left"]
        property list<string> keyRight: ["Right"]
        property list<string> keyEnter: ["Return", "Enter"]
        property list<string> keyEscape: ["Esc"]
        property list<string> keyHome: ["Home"]
        property list<string> keyEnd: ["End"]
      }
      property bool reverseScroll: false
      property bool smoothScrollEnabled: true
    }

    // ui
    property JsonObject ui: JsonObject {
      property string fontDefault: ""
      property string fontFixed: ""
      property real fontDefaultScale: 1.0
      property real fontFixedScale: 1.0
      property bool tooltipsEnabled: true
      property bool scrollbarAlwaysVisible: false
      property bool boxBorderEnabled: false
      property real panelBackgroundOpacity: 0.65
      property bool translucentWidgets: false
      property bool panelsAttachedToBar: false
      property string settingsPanelMode: "controlCenter" // legacy: Migration72 pins to controlCenter; the picker is gone (DDE keeps settings inside the CC frame)
      // Transient tile style: "light" (DDE original opaque tile), "dark"
      // (dark glass), "auto" (follows colorSchemes.darkMode) — DESIGN §1.2
      property string transientSurface: "auto"
      property real transientOpacity: 1.0
      // Scales the popup family (popupShell: menus, arrow popups, mini
      // launcher) token alpha; multiplies the token's tuned ratio
      property real popupOpacity: 1.0
      // Scales border token alpha (DESIGN §1.2); 0 disables panel borders
      property real borderEmphasis: 1.0
      // Multiplies row-height tokens (DESIGN §3.5.4)
      property real rowHeightScale: 1.0
      // Empty = follow the active color scheme; a valid color overrides the
      // accent family (accent/accentAlt/accentAction), DESIGN §5
      property string accentOverride: ""
    }

    // location
    property JsonObject location: JsonObject {
      property string name: ""
      property bool weatherEnabled: true
      property bool weatherShowEffects: true
      property bool useFahrenheit: false
      property bool use12hourFormat: false
      property bool showWeekNumberInCalendar: false
      property bool showCalendarEvents: true
      property bool analogClockInCalendar: false
      property int firstDayOfWeek: -1 // -1 = auto (use locale), 0 = Sunday, 1 = Monday, 6 = Saturday
      property bool hideWeatherTimezone: false
      property bool hideWeatherCityName: false
      property bool autoLocate: false
    }

    // calendar
    property JsonObject calendar: JsonObject {
      property list<var> cards: [
        {
          "id": "calendar-header-card",
          "enabled": true
        },
        {
          "id": "calendar-month-card",
          "enabled": true
        },
        {
          "id": "weather-card",
          "enabled": true
        }
      ]
    }

    // wallpaper
    property JsonObject wallpaper: JsonObject {
      property bool enabled: true
      property bool overviewEnabled: false
      property string directory: ""
      property list<var> monitorDirectories: []
      property bool enableMultiMonitorDirectories: false
      property bool showHiddenFiles: false
      property string viewMode: "single" // "single" | "recursive" | "browse"
      property bool setWallpaperOnAllMonitors: true
      property bool linkLightAndDarkWallpapers: true
      property string fillMode: "crop"
      property color fillColor: "#000000"
      property bool useSolidColor: false
      property color solidColor: "#1a1a2e"
      property bool automationEnabled: false
      property string wallpaperChangeMode: "random" // "random" or "alphabetical"
      property int randomIntervalSec: 300 // 5 min
      property int transitionDuration: 1000 // DDE crossfade ≈ 1 s
      property list<string> transitionType: ["fade", "disc", "stripes", "wipe", "pixelate", "honeycomb"]
      property bool skipStartupTransition: false
      property real transitionEdgeSmoothness: 0.05
      property string panelPosition: "follow_bar"
      property bool useOriginalImages: false
      property real overviewBlur: 0.4
      property real overviewTint: 0.6
      // daemon pre-blur sigma for pre-blurred wallpaper; 0 = auto (3% of the
      // screen's short edge, DESIGN §4)
      property real blurSigma: 0
      // Wallhaven settings
      property bool useWallhaven: false
      property string wallhavenQuery: ""
      property string wallhavenSorting: "relevance"
      property string wallhavenOrder: "desc"
      property string wallhavenCategories: "111" // general,anime,people
      property string wallhavenPurity: "100" // sfw only
      property string wallhavenRatios: ""
      property string wallhavenApiKey: ""
      property string wallhavenResolutionMode: "atleast" // "atleast" or "exact"
      property string wallhavenResolutionWidth: ""

      property string wallhavenResolutionHeight: ""
      property string sortOrder: "name" // "name", "name_desc", "date_desc", "date_asc", "random"
      property list<var> favorites: []
      // Format: [{ "path": "...", "appearance": "light"|"dark", "colorScheme": "...", "darkMode": bool, "useWallpaperColors": bool, "generationMethod": "...", "paletteColors": [...] }]
      // Legacy entries omit "appearance" and use darkMode to infer light vs dark slot.
    }

    // applauncher
    property JsonObject appLauncher: JsonObject {
      property bool enableClipboardHistory: false
      property bool autoPasteClipboard: false
      property bool enableClipPreview: true
      property bool clipboardWrapText: true
      property bool enableClipboardSmartIcons: true
      property bool enableClipboardChips: true
      // DDE launcher view: "fullscreen" | "mini" (DESIGN §3.4)
      property string mode: "fullscreen"
      // DDE launcher layout: "free" | "category"
      property string displayMode: "free"
      // Grid icon size as a fraction of the cell width (0.2-0.6). The user
      // entry is Ctrl+wheel/± inside the fullscreen launcher (§3.4.1); no
      // settings-page control by design (§6).
      property real iconRatio: 0.5
      property list<string> pinnedApps: []
      property bool sortByMostUsed: true
      property string terminalCommand: "alacritty -e"
      property bool customLaunchPrefixEnabled: false
      property string customLaunchPrefix: ""
      // DDE fullscreen browse view: "grid" | "list" (search always lists)
      property string viewMode: "grid"
      property bool showCategories: true
      // Icon mode: "tabler" or "native"
      property string iconMode: "tabler"
      property bool showIconBackground: false
      property bool enableSettingsSearch: true
      property bool enableWindowsSearch: true
      property bool enableSessionSearch: true
      property bool clearSearchOnClose: true
      property bool ignoreMouseInput: false
      property string screenshotAnnotationTool: ""
      property string density: "default" // "compact", "default", "comfortable"
    }

    // control center
    property JsonObject controlCenter: JsonObject {
      property string diskPath: "/"
      // Which gauges the system monitor card shows, in canonical order.
      // Minimum one entry is enforced by the settings UI.
      property list<var> sysmonMetrics: ["cpu", "temp", "mem"]
      // Quick-control strip page order (DESIGN §3.5.2). Pages whose content
      // is fully toggled off or whose service is unavailable drop out of the
      // strip regardless of their position here; unknown ids are ignored.
      property list<var> quickPageOrder: ["cards", "basic", "wifi", "bluetooth", "vpn"]
      property JsonObject shortcuts
      shortcuts: JsonObject {
        property list<var> left: [
          {
            "id": "Network"
          },
          {
            "id": "Bluetooth"
          },
          {
            "id": "WallpaperSelector"
          },
          {
            "id": "PerformanceMode"
          }
        ]
        property list<var> right: [
          {
            "id": "Notifications"
          },
          {
            "id": "PowerProfile"
          },
          {
            "id": "KeepAwake"
          },
          {
            "id": "NightLight"
          }
        ]
      }
      property list<var> cards: [
        {
          "id": "profile-card",
          "enabled": true
        },
        {
          "id": "shortcuts-card",
          "enabled": true
        },
        {
          "id": "audio-card",
          "enabled": true
        },
        {
          "id": "brightness-card",
          "enabled": true
        },
        {
          "id": "weather-card",
          "enabled": true
        },
        {
          "id": "media-sysmon-card",
          "enabled": true
        }
      ]
    }

    // system monitor
    property JsonObject systemMonitor: JsonObject {
      property int cpuWarningThreshold: 80
      property int cpuCriticalThreshold: 90
      property int tempWarningThreshold: 80
      property int tempCriticalThreshold: 90
      property int gpuWarningThreshold: 80
      property int gpuCriticalThreshold: 90
      property int memWarningThreshold: 80
      property int memCriticalThreshold: 90
      property int swapWarningThreshold: 80
      property int swapCriticalThreshold: 90
      property int diskWarningThreshold: 80
      property int diskCriticalThreshold: 90
      property int diskAvailWarningThreshold: 20
      property int diskAvailCriticalThreshold: 10
      property int batteryWarningThreshold: 20
      property int batteryCriticalThreshold: 5
      property bool enableDgpuMonitoring: false // Opt-in: reading dGPU sysfs/nvidia-smi wakes it from D3cold, draining battery
      property bool useCustomColors: false
      property string warningColor: ""
      property string criticalColor: ""
      property string externalMonitor: "resources || missioncenter || jdsystemmonitor || corestats || system-monitoring-center || gnome-system-monitor || plasma-systemmonitor || mate-system-monitor || ukui-system-monitor || deepin-system-monitor || pantheon-system-monitor"
    }

    // performance
    property JsonObject performance: JsonObject {
      property bool disableWallpaper: true
      property bool disableDesktopWidgets: true
    }

    // debug
    property JsonObject debug: JsonObject {
      property bool enabled: false
      property string modules: "" // "" = all modules; "Dock,Tray" = Logger.d allowlist
      property string logLevel: "info" // "info" | "warn" (minimal: warnings + errors only)
    }

    // dock
    property JsonObject dock: JsonObject {
      property bool enabled: true
      property string mode: "fashion" // "fashion" (floating dock), "efficient" (full-width taskbar)
      property int iconSize: 36 // 30, 36, 48
      property string hideMode: "keep-showing" // "keep-showing", "keep-hidden", "smart-hide"
      // Ordered plugin list rendered at the trailing edge of the taskbar in efficient mode.
      // Entries share the same shape as bar widget entries ({id, ...per-widget settings}).
      property list<var> plugins: [
        {
          "id": "Tray"
        },
        {
          "id": "NotificationHistory"
        },
        {
          "id": "Network"
        },
        {
          "id": "Volume"
        },
        {
          "id": "Battery"
        },
        {
          "id": "Clock"
        },
        {
          "id": "SessionMenu"
        },
        {
          "id": "UsbDrive"
        },
        {
          "id": "Trash"
        }
      ]
      // Efficient-mode taskbar layout: the left and center widget zones,
      // stored verbatim including the structural Launcher/Taskbar entries so
      // their settings have a real home. The right zone stays dock.plugins.
      // Efficient mode renders the zones as bar sections; the fashion dock
      // flattens left ++ center ++ dock.plugins into one strip
      // (DockContent.contentList). Edited by the plugins editor
      // (PluginsSubTab, §3.5.3).
      property JsonObject taskbarWidgets: JsonObject {
        property list<var> left: [
          {
            "id": "Launcher"
          },
          {
            "id": "Taskbar"
          }
        ]
        property list<var> center: []
      }
      property string position: "bottom" // "top", "bottom", "left", "right"
      property bool onlySameOutput: true
      property list<string> monitors: [] // holds dock visibility per monitor
      property list<string> pinnedApps: [] // Desktop entry IDs pinned to the dock (e.g., "org.kde.konsole", "firefox.desktop")
      property bool colorizeIcons: false
      property bool launcherUseDistroLogo: false
      property string launcherIcon: ""
      property string launcherIconColor: "none"
      // Launcher icon size in px for both modes; 0 = derive per mode
      // (efficient: 16px glyph; fashion: dock appIconContent — §3.1.4).
      property int launcherIconSize: 0
      // Command opened by the taskbar menu's task-manager entry. It runs
      // inside appLauncher.terminalCommand, so a TUI (btop) or a `cmd1 ||
      // cmd2` fallback chain of GUI monitors both work.
      property string taskManagerCommand: "btop"
      property bool pinnedStatic: false
      property bool groupApps: true // DDE: one item per application
      property string groupContextMenuMode: "extended" // "list", "extended"
      property string groupClickAction: "cycle" // "cycle", "list"
      property double deadOpacity: 0.6
      // Extra multiplier on the dock's maskShell background alpha
      property real backgroundOpacity: 1.0
      // Fashion mode: air on each side of a plugin tile, px (0-24)
      property int pluginSpacing: 4
      // Fashion mode: merge plugin tiles into one shared pill background
      property bool fusedPlugins: false
    }

    // network
    property JsonObject network: JsonObject {
      property string networkPanelView: "wifi"
      property string wifiDetailsViewMode: "grid"   // "grid" or "list"
      property string ethernetDetailsViewMode: "grid"   // "grid" or "list"
      property bool bluetoothHideUnnamedDevices: false
      property bool bluetoothAutoConnect: true
    }

    // session menu
    property JsonObject sessionMenu: JsonObject {
      property bool enableCountdown: true
      property int countdownDuration: 10000
      property bool showKeybinds: true
      property list<var> powerOptions: [
        {
          "action": "shutdown",
          "enabled": true,
          "keybind": "1"
        },
        {
          "action": "reboot",
          "enabled": true,
          "keybind": "2"
        },
        {
          "action": "suspend",
          "enabled": true,
          "keybind": "3"
        },
        {
          "action": "hibernate",
          "enabled": true,
          "keybind": "4"
        },
        {
          "action": "lock",
          "enabled": true,
          "keybind": "5"
        },
        {
          "action": "logout",
          "enabled": true,
          "keybind": "6"
        },
        {
          "action": "rebootToUefi",
          "enabled": true,
          "keybind": "7"
        }
      ]
    }

    // notifications
    property JsonObject notifications: JsonObject {
      property bool enabled: true
      property bool doNotDisturb: false
      property bool enableMarkdown: false
      property string density: "default" // "default", "compact"
      property list<string> monitors: [] // holds notifications visibility per monitor
      property string location: "top_right"
      property bool overlayLayer: true
      property real backgroundOpacity: 1.0
      property bool respectExpireTimeout: false
      property int lowUrgencyDuration: 3
      property int normalUrgencyDuration: 5
      property int criticalUrgencyDuration: 15
      property int maxVisible: 1
      property bool clearDismissed: true
      property JsonObject saveToHistory: JsonObject {
        property bool low: true
        property bool normal: true
        property bool critical: true
      }
      property JsonObject sounds: JsonObject {
        property bool enabled: false
        property real volume: 0.5
        property bool separateSounds: false
        property string criticalSoundFile: ""
        property string normalSoundFile: ""
        property string lowSoundFile: ""
        property string excludedApps: "discord,firefox,chrome,chromium,edge"
      }
      property bool enableMediaToast: false
      property bool enableKeyboardLayoutToast: true
      property bool enableBatteryToast: true
    }

    // on-screen display
    property JsonObject osd: JsonObject {
      property bool enabled: true
      property string location: "bottom_center"
      property int autoHideMs: 1000
      property bool overlayLayer: true
      property list<var> enabledTypes: [OSD.Type.Volume, OSD.Type.InputVolume, OSD.Type.Brightness]
      property list<string> monitors: [] // holds osd visibility per monitor
    }

    // audio
    property JsonObject audio: JsonObject {
      property int volumeStep: 5
      property bool volumeOverdrive: false
      property int spectrumFrameRate: 30
      property string visualizerType: "linear"
      property bool spectrumMirrored: true
      property list<string> mprisBlacklist: []
      property string preferredPlayer: ""
      property bool volumeFeedback: false
      property string volumeFeedbackSoundFile: ""
    }

    // brightness
    property JsonObject brightness: JsonObject {
      property int brightnessStep: 5
      property bool enforceMinimum: true
      property bool enableDdcSupport: false
      property list<var> backlightDeviceMappings: []
      // Format: [{ "output": "eDP-1", "device": "/sys/class/backlight/intel_backlight" }]
    }

    property JsonObject colorSchemes: JsonObject {
      property bool useWallpaperColors: false
      property string predefinedScheme: "Deepin"
      property bool darkMode: true
      property string schedulingMode: "off"
      property string manualSunrise: "06:30"
      property string manualSunset: "18:30"
      property string generationMethod: "tonal-spot"
      property string monitorForColors: ""
      property bool syncGsettings: true
      property bool runDarkmanHooks: true
    }

    // templates toggles
    property JsonObject templates: JsonObject {
      property list<var> activeTemplates: []
      // Format: [{ "id": "gtk", "enabled": true }, { "id": "qt", "enabled": true }, ...]
      property bool enableUserTheming: false
    }

    // night light
    property JsonObject nightLight: JsonObject {
      property bool enabled: false
      property bool forced: false
      property bool autoSchedule: true
      property string nightTemp: "4000"
      property string dayTemp: "6500"
      property string manualSunrise: "06:30"
      property string manualSunset: "18:30"
    }

    // hooks
    property JsonObject hooks: JsonObject {
      property bool enabled: false
      property string wallpaperChange: ""
      property string darkModeChange: ""
      property string screenLock: ""
      property string screenUnlock: ""
      property string performanceModeEnabled: ""
      property string performanceModeDisabled: ""
      property string startup: ""
      property string session: ""
      property string colorGeneration: ""
    }

    // idle management
    property JsonObject idle: JsonObject {
      property bool enabled: false
      property int screenOffTimeout: 600    // seconds, 0 = disabled
      property int lockTimeout: 660         // seconds, 0 = disabled
      property int suspendTimeout: 1800     // seconds, 0 = disabled
      property int fadeDuration: 5       // seconds of fade-to-black before action fires
      property string screenOffCommand: ""
      property string lockCommand: ""
      property string suspendCommand: ""
      property string resumeScreenOffCommand: ""
      property string resumeLockCommand: ""
      property string resumeSuspendCommand: ""
      property string customCommands: "[]" // JSON array of {timeout, command, resumeCommand}
    }

    // desktop widgets
    property JsonObject desktopWidgets: JsonObject {
      property bool enabled: false
      property bool overviewEnabled: true
      property bool gridSnap: false
      property bool gridSnapScale: false
      property list<var> monitorWidgets: []
      // Format: [{ "name": "DP-1", "widgets": [...] }, { "name": "HDMI-1", "widgets": [...] }]
    }
  }

  // -----------------------------------------------------
  // Preprocess paths by adding trailing "/"
  function ensureTrailingSlash(path) {
    return path.endsWith("/") ? path : path + "/";
  }

  // -----------------------------------------------------
  // Preprocess paths by expanding "~" to user's home directory
  function preprocessPath(path) {
    if (typeof path !== "string" || path === "") {
      return path;
    }

    // Expand "~" to user's home directory
    if (path.startsWith("~/")) {
      return Quickshell.env("HOME") + path.substring(1);
    } else if (path === "~") {
      return Quickshell.env("HOME");
    }

    return path;
  }

  // -----------------------------------------------------
  // Get default value for a setting path (e.g., "general.scaleRatio" or "bar.position")
  // Returns undefined if not found
  function getDefaultValue(path) {
    if (!root._defaultSettings) {
      return undefined;
    }

    var parts = path.split(".");
    var current = root._defaultSettings;

    for (var i = 0; i < parts.length; i++) {
      if (current === undefined || current === null) {
        return undefined;
      }
      current = current[parts[i]];
    }

    return current;
  }

  // -----------------------------------------------------
  // Compare current value with default value
  // Returns true if values differ, false if they match or default is not found
  function isValueChanged(path, currentValue) {
    var defaultValue = getDefaultValue(path);
    if (defaultValue === undefined) {
      return false; // Can't compare if default not found
    }

    // Deep comparison for objects and arrays
    if (typeof currentValue === "object" && typeof defaultValue === "object") {
      return JSON.stringify(currentValue) !== JSON.stringify(defaultValue);
    }

    // Simple comparison for primitives
    return currentValue !== defaultValue;
  }

  // -----------------------------------------------------
  // Format default value for tooltip display
  // Returns a human-readable string representation of the default value
  function formatDefaultValueForTooltip(path) {
    var defaultValue = getDefaultValue(path);
    if (defaultValue === undefined) {
      return "";
    }

    // Format based on type
    if (typeof defaultValue === "boolean") {
      return defaultValue ? "true" : "false";
    } else if (typeof defaultValue === "number") {
      return defaultValue.toString();
    } else if (typeof defaultValue === "string") {
      return defaultValue === "" ? "(empty)" : defaultValue;
    } else if (Array.isArray(defaultValue)) {
      return defaultValue.length === 0 ? "(empty)" : "[" + defaultValue.length + " items]";
    } else if (typeof defaultValue === "object") {
      return "(object)";
    }

    return String(defaultValue);
  }

  // -----------------------------------------------------
  // Helper to find a screen override entry by name in the array
  // Format: [{ "name": "HDMI-A-1", "position": "left" }, ...]
  // Note: QML's list<var> is not a true JS array, so we check for .length instead of Array.isArray()
  function _findScreenOverride(screenName) {
    var overrides = data.bar.screenOverrides;
    if (!screenName || !overrides || overrides.length === undefined) {
      return null;
    }
    for (var i = 0; i < overrides.length; i++) {
      if (overrides[i] && overrides[i].name === screenName) {
        return overrides[i];
      }
    }
    return null;
  }

  // Helper to find index of a screen override entry
  function _findScreenOverrideIndex(screenName) {
    var overrides = data.bar.screenOverrides;
    if (!screenName || !overrides || overrides.length === undefined) {
      return -1;
    }
    for (var i = 0; i < overrides.length; i++) {
      if (overrides[i] && overrides[i].name === screenName) {
        return i;
      }
    }
    return -1;
  }

  // -----------------------------------------------------
  // Check if a screen's overrides are enabled
  // Returns true if enabled flag is true or undefined (backward compat)
  // Returns false only if enabled is explicitly false
  function isScreenOverrideEnabled(screenName) {
    var override = _findScreenOverride(screenName);
    if (!override) {
      return false;
    }
    return override.enabled !== false;
  }

  // -----------------------------------------------------
  // Edge of the taskbar/dock on this screen (screen override, else dock.position).
  // This is the "taskbar edge" semantic — launchers, dock panels and the
  // screen-override editor follow it regardless of the optional status bar.
  function getTaskbarPositionForScreen(screenName) {
    var override = _findScreenOverride(screenName);
    if (override && override.enabled !== false && override.position !== undefined) {
      return override.position;
    }
    return data.dock.position || "bottom";
  }

  // -----------------------------------------------------
  // Edge of the bar window on this screen. In efficient mode the taskbar IS
  // the bar. In fashion mode the bar window only exists when the optional
  // status bar is enabled, where it sits on bar.position (bar.monitors picks
  // which screens); with no status bar there is no bar window, so fall back
  // to the taskbar edge — callers on widgets that never render stay harmless.
  function getBarPositionForScreen(screenName) {
    if (data.dock.mode === "fashion" && data.bar.enabled) {
      return data.bar.position || "top";
    }
    return getTaskbarPositionForScreen(screenName);
  }

  // -----------------------------------------------------
  // Get effective bar widgets for a screen (with inheritance)
  // If the screen has widget overrides and overrides are enabled, use them.
  // In efficient (taskbar) mode left/center come from dock.taskbarWidgets
  // (Launcher + Taskbar are stored entries); the right zone stays the
  // ordered dock.plugins list plus a synthesized ShowDesktop terminator.
  function getBarWidgetsForScreen(screenName) {
    var override = _findScreenOverride(screenName);
    if (override && override.enabled !== false && override.widgets !== undefined) {
      return override.widgets;
    }
    if (data.dock.mode === "efficient") {
      var plugins = data.dock.plugins || [];
      var right = [];
      for (var i = 0; i < plugins.length; i++) {
        if (plugins[i] && plugins[i].id) {
          right.push(plugins[i]);
        }
      }
      right.push({
                   "id": "ShowDesktop"
                 });
      var zones = data.dock.taskbarWidgets;
      return {
        "left": (zones && zones.left) || [],
        "center": (zones && zones.center) || [],
        "right": right,
        "dock": plugins
      };
    }
    // "dock" mirrors dock.plugins in every mode so dock-loaded widgets can
    // resolve their per-instance settings via the usual section/index lookup.
    // The fashion dock's own strip content is not this bar.widgets list: it
    // flattens dock.taskbarWidgets.left ++ center ++ dock.plugins into one
    // sequence (DockContent.contentList), the same lists the taskbar-mode
    // editor writes — Launcher/Taskbar are stored entries there.
    var base = data.bar.widgets;
    return {
      "left": base.left || [],
      "center": base.center || [],
      "right": base.right || [],
      "dock": data.dock.plugins || []
    };
  }

  // -----------------------------------------------------
  // Per-instance settings object for a bar widget: the entry at
  // section/sectionWidgetIndex of the screen's effective widget list.
  // Pure read on the getBarWidgetsForScreen data path — bar widgets call
  // this from a property binding so instances refresh when settings change.
  // Fashion dock plugins bypass this entirely: BarWidgetLoader injects the
  // dock.plugins entry itself (Modules/Dock/DockContent.qml).
  function getWidgetSettings(screenName, section, sectionWidgetIndex) {
    if (section && sectionWidgetIndex >= 0 && screenName) {
      var widgets = getBarWidgetsForScreen(screenName)[section];
      if (widgets && sectionWidgetIndex < widgets.length && widgets[sectionWidgetIndex]) {
        return widgets[sectionWidgetIndex];
      }
    }
    return {};
  }

  // -----------------------------------------------------
  // Get effective bar density for a screen (with inheritance)
  // If the screen has a density override and overrides are enabled, use it; otherwise use global default
  function getBarDensityForScreen(screenName) {
    var override = _findScreenOverride(screenName);
    if (override && override.enabled !== false && override.density !== undefined) {
      return override.density;
    }
    return data.bar.density || "default";
  }

  // -----------------------------------------------------
  // Get effective bar display mode for a screen (with inheritance)
  // If the screen has a displayMode override and overrides are enabled, use it;
  // otherwise map dock.hideMode to the bar's display modes.
  // NB: the smart-hide "logged once" flag lives on the function object inside
  // getBarDisplayModeForScreen (see below) — a QML property write inside a
  // binding dependency would re-dirty every binding that calls it.
  function getBarDisplayModeForScreen(screenName) {
    var override = _findScreenOverride(screenName);
    if (override && override.enabled !== false && override.displayMode !== undefined) {
      return override.displayMode;
    }
    // The optional status bar owns its own display mode — dock.hideMode is
    // the dock's, not the bar's (the dock auto-hide path reads it directly).
    if (data.dock.mode === "fashion" && data.bar.enabled) {
      return data.bar.displayMode || "always_visible";
    }
    switch (data.dock.hideMode) {
    case "keep-hidden":
      return "auto_hide";
    case "smart-hide":
      // Real window-overlap detection is not available on all compositors;
      // fall back to auto-hide like DDE does when the compositor can't report it.
      // The flag lives on the function object: writing a tracked QML property
      // here would re-dirty the bindings that call this function.
      if (getBarDisplayModeForScreen._smartHideLogged !== true) {
        getBarDisplayModeForScreen._smartHideLogged = true;
        Logger.i("Settings", "dock.hideMode 'smart-hide' is not supported by this compositor; falling back to 'keep-hidden'");
      }
      return "auto_hide";
    case "keep-showing":
    default:
      return "always_visible";
    }
  }

  // -----------------------------------------------------
  // The taskbar is always "simple" in efficient mode; in fashion mode the
  // optional status bar exists and follows its own barType (framed/floating,
  // DESIGN.md §6).
  function getEffectiveBarType() {
    if (data.dock.mode === "efficient")
      return "simple";
    return data.bar.barType;
  }

  // Efficient mode never floats either — the taskbar is always edge-flush.
  function isBarFloating() {
    if (data.dock.mode === "efficient")
      return false;
    return data.bar.floating;
  }

  // -----------------------------------------------------
  // Write per-widget settings for a dock.plugins entry (efficient mode).
  // Replace, not merge: callers always hand complete entries, and a merge
  // would resurrect keys the writer intentionally dropped — reset-to-default
  // writes {id} + registry defaults and must not keep stale saved keys.
  function setDockPluginSettings(index, settings) {
    var plugins = JSON.parse(JSON.stringify(data.dock.plugins || []));
    if (index < 0 || index >= plugins.length || !settings)
      return;
    var entry = Object.assign({}, settings);
    var slotId = plugins[index] && plugins[index].id;
    // The entry id is structural — a settings payload must never rename the
    // slot it lands in (a foreign-id payload once overwrote the Taskbar entry
    // elsewhere and the app strip vanished).
    if (slotId && entry.id !== slotId) {
      if (entry.id !== undefined)
        Logger.w("Settings", "dock.plugins settings payload id '" + entry.id + "' does not match slot id '" + slotId + "' — keeping entry identity");
      entry.id = slotId;
    }
    plugins[index] = entry;
    data.dock.plugins = plugins;
    saveImmediate();
  }

  // -----------------------------------------------------
  // Check if a screen has any overrides, optionally for a specific property
  function hasScreenOverride(screenName, property) {
    var override = _findScreenOverride(screenName);
    if (!override) {
      return false;
    }
    if (property) {
      return override[property] !== undefined;
    }
    // Check if screen has any override property (besides "name")
    var keys = Object.keys(override);
    return keys.length > 1 || (keys.length === 1 && keys[0] !== "name");
  }

  // -----------------------------------------------------
  // Get the screen override entry directly (for in-place modifications)
  // Returns the actual entry object from the array, not a copy
  function getScreenOverrideEntry(screenName) {
    return _findScreenOverride(screenName);
  }

  // -----------------------------------------------------
  // Set a per-screen override
  function setScreenOverride(screenName, property, value) {
    if (!screenName)
      return;

    var overrides = JSON.parse(JSON.stringify(data.bar.screenOverrides || []));
    if (overrides.length === undefined) {
      overrides = [];
    }

    var index = -1;
    for (var i = 0; i < overrides.length; i++) {
      if (overrides[i] && overrides[i].name === screenName) {
        index = i;
        break;
      }
    }

    if (index === -1) {
      // Create new entry
      var newEntry = {
        "name": screenName
      };
      newEntry[property] = value;
      overrides.push(newEntry);
    } else {
      // Update existing entry
      overrides[index][property] = value;
    }
    data.bar.screenOverrides = overrides;
  }

  // -----------------------------------------------------
  // Clear a per-screen override (revert to global default)
  // If property is null, clears all overrides for that screen
  function clearScreenOverride(screenName, property) {
    if (!screenName)
      return;

    var overrides = data.bar.screenOverrides;
    if (!overrides || overrides.length === undefined) {
      return;
    }

    overrides = JSON.parse(JSON.stringify(overrides));

    var index = -1;
    for (var i = 0; i < overrides.length; i++) {
      if (overrides[i] && overrides[i].name === screenName) {
        index = i;
        break;
      }
    }

    if (index === -1) {
      return;
    }

    if (property) {
      delete overrides[index][property];
      // Remove screen entry if only "name" remains
      var keys = Object.keys(overrides[index]);
      if (keys.length <= 1 && (keys.length === 0 || keys[0] === "name")) {
        overrides.splice(index, 1);
      }
    } else {
      overrides.splice(index, 1);
    }
    data.bar.screenOverrides = overrides;
  }

  // -----------------------------------------------------
  // Public function to trigger immediate settings saving
  function saveImmediate() {
    // 加载未完成或迁移挂起时禁止落盘：此时 adapter 里还是旧版本内容（或还没读到文件），
    // 写回会把旧配置标成新版本，也会盖掉 daemon 刚迁移好的文件。
    if (!root.isLoaded || root._migrationPending)
      return;
    // 只读期间不写盘，并明确告知用户这次修改没有保存。
    if (root._configReadOnly) {
      notifyReadOnlySaveBlocked();
      return;
    }
    // Open the self-write suppression window: our own write triggers the
    // file watchers / config.state rev updates, and the debounced reload of
    // that echo would re-read and re-parse the exact content the adapter
    // already holds (plus one settingsReloaded broadcast). 500 ms covers the
    // 200 ms reload debounce with margin; see externalReloadTimer for the
    // fail-open semantics.
    suppressExternalReloadUntil = Date.now() + 500;
    if (!NosdCore.connected) {
      // daemon 未连接：退回 FileView 的本地原子写（同目录临时文件 + rename），
      // 断连期间的修改不会因为退出 shell 而丢失。写走不带 adapter 的
      // offlineSettingsSink：绑定了 adapter 的 settingsFileView 写完时会把
      // adapter 反序列化回刚写出的快照，写盘期间的修改当场丢失。
      Logger.d("Settings", "nosd-daemon is not connected; saving settings through the local file view");
      offlineSettingsSink.setText(JSON.stringify(QtObj2JS.qtObjectToPlainObject(adapter), null, 2));
      return;
    }
    // Atomic write in the daemon (same-dir temp file + fsync + rename).
    NosdCore.call("config.save", {
                    "data": QtObj2JS.qtObjectToPlainObject(adapter)
                  }, function (ok, _result, error) {
                    if (!ok) {
                      root.notifySaveFailed(error || "unknown error");
                      return;
                    }
                    root.settingsSaved();
                  });
  }

  // 本地写盘真的完成：只有 FileView 给出 saved 才发 settingsSaved，并把
  // 自写抑制窗口按写完成时刻重新打开（文件监视的 echo 慢半拍落到窗口外时，
  // 那次热重载会把 adapter 倒回磁盘旧内容）。
  function _onLocalWriteDone() {
    suppressExternalReloadUntil = Date.now() + 500;
    root.settingsSaved();
  }

  // 两条写入路径共用的保存失败提示：daemon 的 config.save 与断连时的本地写。
  function notifySaveFailed(reason) {
    Logger.e("Settings", "Saving settings failed: " + reason);
    ToastService.showWarning(I18n.tr("toast.settings.not-saved"), I18n.tr("toast.settings.save-failed-description", {
                                                                            "error": reason
                                                                          }), 6000);
  }

  // 只读期间第一次被拦下的保存明确告知用户，之后本次只读周期不再重复弹。
  function notifyReadOnlySaveBlocked() {
    if (root._readOnlySaveNotified)
      return;
    root._readOnlySaveNotified = true;
    Logger.w("Settings", "Settings change not saved: settings.json is read-only");
    ToastService.showWarning(I18n.tr("toast.settings.not-saved"), I18n.tr("toast.settings.readonly-description"), 6000);
  }

  // -----------------------------------------------------
  // Corrupt-content recovery: rename the unparseable file aside so no
  // adapter write can overwrite it, then let the caller restart the load
  // (the ENOENT branch rewrites defaults over a now-missing file).
  function handleCorruptSettings(parseError) {
    const backupPath = settingsFile + ".corrupt-" + Qt.formatDateTime(new Date(), "yyyyMMdd-HHmmss"); // locale-exempt: explicit filename timestamp, not UI text
    Logger.e("Settings", "settings.json is not valid JSON (" + parseError + "), backing up to " + backupPath);
    recoveredFromCorruptSettings = true;
    corruptBackupProcess.command = ["sh", "-c", "mv \"" + settingsFile + "\" \"" + backupPath + "\""];
    corruptBackupProcess.running = true;
  }

  // -----------------------------------------------------
  // Release the startup gate on in-memory defaults, without touching disk:
  // used when the settings file exists but cannot be read, and when a
  // corrupt file could not be backed up. Idempotent — repeated load
  // failures must not re-emit settingsLoaded.
  function startWithInMemoryDefaults() {
    if (!root.isLoaded) {
      root.isLoaded = true;
      root.settingsLoaded();
    }
  }

  // -----------------------------------------------------
  // Generate default settings: for reference only, not used by the shell
  function generateDefaultSettings() {
    try {
      Logger.d("Settings", "Generating settings-default.json");

      // Prepare a clean JSON
      var plainAdapter = QtObj2JS.qtObjectToPlainObject(adapter);
      var jsonData = JSON.stringify(plainAdapter, null, 2);

      var defaultPath = Quickshell.shellDir + "/Assets/settings-default.json";

      Quickshell.execDetached(["sh", "-c", `cat > "${defaultPath}" << 'NOSD_EOF'\n${jsonData}\nNOSD_EOF`]);
    } catch (error) {
      Logger.e("Settings", "Failed to generate default settings file: " + error);
    }
  }

  // -----------------------------------------------------
  // Generate default widget settings: for reference only, not used by the shell
  function generateWidgetDefaultSettings() {
    try {
      Logger.d("Settings", "Generating settings-widgets-default.json");

      var output = {
        "bar": QtObj2JS.qtObjectToPlainObject(BarWidgetRegistry.widgetMetadata),
        "controlCenter": QtObj2JS.qtObjectToPlainObject(ControlCenterWidgetRegistry.widgetMetadata),
        "desktop": QtObj2JS.qtObjectToPlainObject(DesktopWidgetRegistry.widgetMetadata)
      };
      var jsonData = JSON.stringify(output, null, 2);

      var defaultPath = Quickshell.shellDir + "/Assets/settings-widgets-default.json";

      Quickshell.execDetached(["sh", "-c", `cat > "${defaultPath}" << 'NOSD_EOF'\n${jsonData}\nNOSD_EOF`]);
    } catch (error) {
      Logger.e("Settings", "Failed to generate widget default settings file: " + error);
    }
  }

  // -----------------------------------------------------
  // 启动迁移：daemon 的 ConfigStore 在 config.load 时从当前磁盘读取配置、
  // 跑完整迁移链并原子落盘，因此这里不回传 QML 手里的旧快照——那会覆盖
  // 读取之后写入的较新配置。daemon 未连接时先等，超时按失败处理。
  function _startMigrationInDaemon() {
    Logger.i("Settings", "Migrating settings from v" + (Settings.data.settingsVersion || 0) + " to v" + settingsVersion + " via nosd-daemon");
    root._migrationNeeded = true;
    root._migrationPending = true;
    if (NosdCore.connected) {
      _runDaemonMigration();
    } else {
      migrationWaitTimer.elapsedMs = 0;
      migrationWaitTimer.restart();
    }
  }

  function _runDaemonMigration() {
    migrationWaitTimer.stop();
    if (!root._migrationPending)
      return;
    NosdCore.call("config.load", {}, function (ok, result, error) {
      if (!root._migrationPending)
        return;
      if (!ok) {
        root._failMigration("config.load failed: " + (error || "unknown error"));
        return;
      }
      const version = (result && typeof result.settingsVersion === "number") ? result.settingsVersion : 0;
      if (version > settingsVersion) {
        // daemon 读到的配置比本 shell 更新：重试也迁移不了，只读运行。
        root._migrationPending = false;
        root._migrationNeeded = false;
        root._enterReadOnly("settings.json is at v" + version + ", newer than v" + settingsVersion);
        return;
      }
      if (version < settingsVersion) {
        root._failMigration("nosd-daemon left settings at v" + version);
        return;
      }
      root._migrationPending = false;
      root._migrationNeeded = false;
      root._configReadOnly = false;
      root._readOnlySaveNotified = false;
      Logger.i("Settings", "Settings migrated and saved by nosd-daemon");
      // Reload through FileView so the adapter picks up the migrated JSON;
      // a still-unloaded shell completes isLoaded/settingsLoaded in onLoaded.
      root.reloadSettings = !root.isLoaded;
      settingsFileView.reload();
    });
  }

  // 迁移失败/超时：不改版本、不落盘，daemon 连接/重连后由 _migrationNeeded 重试。
  function _failMigration(reason) {
    root._migrationPending = false;
    root._enterReadOnly("migration unavailable: " + reason);
  }

  // 只读运行：照旧放行启动闸门，但不动 settingsVersion，也不允许保存写盘。
  function _enterReadOnly(reason) {
    Logger.e("Settings", "Running with settings.json read-only (" + reason + "); the file is left untouched");
    if (root._configReadOnly)
      return;
    root._configReadOnly = true;
    // 进入只读时已经提示过用户：之后的 saveTimer 与 adapter 填充触发的保存同样被拦下，
    // 但不重复弹同一句话。
    root._readOnlySaveNotified = true;
    ToastService.showWarning(I18n.tr("toast.settings.not-saved"), I18n.tr("toast.settings.readonly-description"), 6000);
    startWithInMemoryDefaults();
    upgradeSettings();
  }

  function _completeSettingsLoad() {
    root.reloadSettings = false;
    // Finally, update our local settings version
    adapter.settingsVersion = settingsVersion;
    // 默认文件已经在这次加载里生效：之后的加载和外部热重载一律走版本门。
    root.isFreshInstall = false;

    // Emit the signal
    root.isLoaded = true;
    root.settingsLoaded();

    upgradeSettings();
  }

  // -----------------------------------------------------
  // If the settings structure has changed, ensure
  // backward compatibility by upgrading the settings
  function upgradeSettings() {
    // Wait for BarWidgetRegistry to be ready
    if (!BarWidgetRegistry.widgets || Object.keys(BarWidgetRegistry.widgets).length === 0) {
      Logger.d("Settings", "BarWidgetRegistry not ready, deferring upgrade");
      Qt.callLater(upgradeSettings);
      return;
    }

    // -----------------
    const sections = ["left", "center", "right"];

    // 1. remove any non existing bar widget type
    var removedWidget = false;
    for (var s = 0; s < sections.length; s++) {
      const sectionName = sections[s];
      const widgets = adapter.bar.widgets[sectionName];
      // Iterate backward through the widgets array, so it does not break when removing a widget
      for (var i = widgets.length - 1; i >= 0; i--) {
        var widget = widgets[i];
        if (!BarWidgetRegistry.hasWidget(widget.id)) {
          Logger.w(`Settings`, `!!! Deleted invalid bar widget ${widget.id} !!!`);
          widgets.splice(i, 1);
          removedWidget = true;
        }
      }
    }

    // -----------------
    // 2. remove any non existing control center widget type
    const ccSections = ["left", "right"];
    for (var s = 0; s < ccSections.length; s++) {
      const sectionName = ccSections[s];
      const shortcuts = adapter.controlCenter.shortcuts[sectionName];
      for (var i = shortcuts.length - 1; i >= 0; i--) {
        var shortcut = shortcuts[i];
        if (!ControlCenterWidgetRegistry.hasWidget(shortcut.id)) {
          Logger.w(`Settings`, `!!! Deleted invalid control center widget ${shortcut.id} !!!`);
          shortcuts.splice(i, 1);
          removedWidget = true;
        }
      }
    }

    // -----------------
    // 3. remove any non existing desktop widget type
    const monitorWidgets = adapter.desktopWidgets.monitorWidgets;
    for (var m = 0; m < monitorWidgets.length; m++) {
      const monitor = monitorWidgets[m];
      if (!monitor.widgets)
        continue;
      for (var i = monitor.widgets.length - 1; i >= 0; i--) {
        var desktopWidget = monitor.widgets[i];
        if (!DesktopWidgetRegistry.hasWidget(desktopWidget.id)) {
          Logger.w(`Settings`, `!!! Deleted invalid desktop widget ${desktopWidget.id} !!!`);
          monitor.widgets.splice(i, 1);
          removedWidget = true;
        }
      }
    }

    // -----------------
    // 4. upgrade user widget settings
    for (var s = 0; s < sections.length; s++) {
      const sectionName = sections[s];
      for (var i = 0; i < adapter.bar.widgets[sectionName].length; i++) {
        var widget = adapter.bar.widgets[sectionName][i];

        // Check if widget registry supports user settings, if it does not, then there is nothing to do
        if (BarWidgetRegistry.widgetMetadata[widget.id] === undefined) {
          continue;
        }

        if (upgradeWidget(widget)) {
          Logger.d("Settings", `Upgraded ${widget.id} widget:`, JSON.stringify(widget));
        }
      }
    }
  }

  // -----------------------------------------------------
  // Function to clean up deprecated user/custom bar widgets settings
  function upgradeWidget(widget) {
    // Backup the widget definition before altering
    const widgetBefore = JSON.stringify(widget);

    // Get all existing custom settings keys
    const keys = Object.keys(BarWidgetRegistry.widgetMetadata[widget.id]);

    // Delete deprecated user settings from the wiget
    for (const k of Object.keys(widget)) {
      if (k === "id") {
        continue;
      }
      if (!keys.includes(k)) {
        delete widget[k];
      }
    }

    // Inject missing default setting (metaData) from BarWidgetRegistry
    for (var i = 0; i < keys.length; i++) {
      const k = keys[i];
      if (k === "id") {
        continue;
      }

      if (widget[k] === undefined) {
        widget[k] = BarWidgetRegistry.widgetMetadata[widget.id][k];
      }
    }

    // Compare settings, to detect if something has been upgraded
    const widgetAfter = JSON.stringify(widget);
    return (widgetAfter !== widgetBefore);
  }
}

import Nosd.Core 1.0
import QtQuick
import QtQuick.Effects
import QtQuick.Layouts
import Quickshell
import Quickshell.Wayland
import qs.Commons
import qs.Services.Hardware
import qs.Services.Media
import qs.Services.UI
import qs.Widgets

// Unified OSD component that displays volume, input volume, and brightness changes
Variants {
  id: osd

  // Do not change the order or it will break settings.
  enum Type {
    Volume,
    InputVolume,
    Brightness,
    LockKey
  }

  model: Quickshell.screens.filter(screen => (Settings.data.osd.monitors.includes(screen.name) || Settings.data.osd.monitors.length === 0) && Settings.data.osd.enabled)

  delegate: Loader {
    id: root
    required property ShellScreen modelData
    // modelData can hold a stale ShellScreen (PanelService.liveScreen)
    readonly property ShellScreen liveScreen: PanelService.liveScreen(modelData)
    active: false

    // OSD State
    property int currentOSDType: -1 // OSD.Type enum value, -1 means none
    property bool startupComplete: false
    property real currentBrightness: 0
    property bool suppressInputOSD: false

    // Lock Key States
    property string lastLockKeyChanged: "" // "caps", "num", "scroll", or ""

    // Current values (computed properties)
    readonly property real currentVolume: AudioService.volume
    readonly property bool isMuted: AudioService.muted
    readonly property real currentInputVolume: AudioService.inputVolume
    readonly property bool isInputMuted: AudioService.inputMuted
    readonly property real epsilon: 0.005

    // LockKey OSD enabled state (reactive to settings)
    readonly property bool lockKeyOSDEnabled: {
      const enabledTypes = Settings.data.osd.enabledTypes || [];
      if (enabledTypes.length === 0)
        return false;
      return enabledTypes.includes(OSD.Type.LockKey);
    }

    readonly property var validIcons: {
      const iconKeys = Object.keys(Icons.icons);
      const aliasKeys = Object.keys(Icons.aliases);
      return new Set([...iconKeys, ...aliasKeys]);
    }

    function getIcon() {
      switch (currentOSDType) {
      case OSD.Type.Volume:
        if (isMuted)
          return "volume-mute";
        // Show volume-x icon when volume is effectively 0% (within rounding threshold)
        if (currentVolume < root.epsilon)
          return "volume-x";
        return currentVolume <= 0.5 ? "volume-low" : "volume-high";
      case OSD.Type.InputVolume:
        return isInputMuted ? "microphone-off" : "microphone";
      case OSD.Type.Brightness:
        // Show sun-off icon when brightness is effectively 0% (within rounding threshold)
        if (currentBrightness < root.epsilon)
          return "sun-off";
        return currentBrightness <= 0.5 ? "brightness-low" : "brightness-high";
      case OSD.Type.LockKey:
        return "keyboard";
      default:
        return "";
      }
    }

    function getCurrentValue() {
      switch (currentOSDType) {
      case OSD.Type.Volume:
        return isMuted ? 0 : currentVolume;
      case OSD.Type.InputVolume:
        return isInputMuted ? 0 : currentInputVolume;
      case OSD.Type.Brightness:
        return currentBrightness;
      case OSD.Type.LockKey:
        return 1.0; // Always show 100% when showing lock key status

      default:
        return 0;
      }
    }

    function getMaxValue() {
      if (currentOSDType === OSD.Type.Volume || currentOSDType === OSD.Type.InputVolume) {
        return Settings.data.audio.volumeOverdrive ? 1.5 : 1.0;
      }
      return 1.0;
    }

    function getDisplayPercentage() {
      if (currentOSDType === OSD.Type.LockKey) {
        // For lock keys, return the pre-determined status text
        return lastLockKeyChanged;
      }

      const value = getCurrentValue();
      const max = getMaxValue();
      if ((currentOSDType === OSD.Type.Volume || currentOSDType === OSD.Type.InputVolume) && Settings.data.audio.volumeOverdrive) {
        const pct = Math.round(value * 100);
        return pct + "%";
      }
      const pct = Math.round(Math.min(max, value) * 100);
      return pct + "%";
    }

    function getIconColor() {
      const isMutedState = (currentOSDType === OSD.Type.Volume && isMuted) || (currentOSDType === OSD.Type.InputVolume && isInputMuted);
      if (isMutedState)
        return Colors.alert;

      return Colors.onTransient;
    }

    property var brightnessMap: ({})
    property bool _brightnessPrimed: false
    property var _lockKeysBaseline: ({
      "caps": false,
      "num": false,
      "scroll": false
    })
    property bool _lockKeysSyncOnly: true

    function _currentBrightnessMap() {
      return HardwareUi.brightnessDeviceMap(NosdCore.listModel("hardware.brightness"), NosdCore.topic("hardware.brightness").data, Settings.data.brightness.enableDdcSupport);
    }

    // 若 OSD 创建时 daemon 已就绪，先把当前亮度记为基线，否则首次变化会被吞掉。
    function syncBrightnessBaseline() {
      const topic = NosdCore.topic("hardware.brightness");
      const model = NosdCore.listModel("hardware.brightness");
      if (topic.ready === true || model.count > 0 || topic.data.available === true) {
        root.brightnessMap = root._currentBrightnessMap();
        root._brightnessPrimed = true;
      }
    }

    // Brightness Handling
    function handleBrightnessTopicChange() {
      const nextMap = root._currentBrightnessMap();
      if (!root._brightnessPrimed) {
        root.brightnessMap = nextMap;
        root._brightnessPrimed = true;
        return;
      }
      const changed = HardwareUi.changedBrightness(root.brightnessMap, nextMap);
      root.brightnessMap = nextMap;
      if (changed !== null)
        root.onBrightnessChanged(changed);
    }

    function _lockKeyState() {
      const data = NosdCore.topic("hardware.lockkeys").data;
      return {
        "caps": data.capsLock === true,
        "num": data.numLock === true,
        "scroll": data.scrollLock === true
      };
    }

    function syncLockKeyBaseline() {
      const topic = NosdCore.topic("hardware.lockkeys");
      root._lockKeysBaseline = root._lockKeyState();
      root._lockKeysSyncOnly = root.lockKeyOSDEnabled && !topic.ready;
    }

    function handleLockKeyTopicChange() {
      const state = root._lockKeyState();
      if (!root.lockKeyOSDEnabled) {
        root._lockKeysBaseline = state;
        return;
      }
      if (root._lockKeysSyncOnly) {
        root._lockKeysBaseline = state;
        root._lockKeysSyncOnly = false;
        return;
      }
      const prev = root._lockKeysBaseline;
      root._lockKeysBaseline = state;
      if (prev.caps !== state.caps) {
        root.lastLockKeyChanged = state.caps ? "CAPS ON" : "CAPS OFF";
        root.showOSD(OSD.Type.LockKey);
      } else if (prev.num !== state.num) {
        root.lastLockKeyChanged = state.num ? "NUM ON" : "NUM OFF";
        root.showOSD(OSD.Type.LockKey);
      } else if (prev.scroll !== state.scroll) {
        root.lastLockKeyChanged = state.scroll ? "SCROLL ON" : "SCROLL OFF";
        root.showOSD(OSD.Type.LockKey);
      }
    }

    function onBrightnessChanged(newBrightness) {
      if (!root)
        return;

      root.currentBrightness = newBrightness;
      // Don't show OSD if brightness panel is open
      var brightnessPanel = PanelService.getPanel("brightnessPanel", root.modelData);
      var controlCenterPanel = PanelService.getPanel("controlCenterPanel", root.modelData);

      if (brightnessPanel && brightnessPanel.isPanelOpen)
        return;
      if (controlCenterPanel && controlCenterPanel.isPanelOpen) {
        var cards = Settings.data.controlCenter.cards || [];
        if (cards.some(c => c.enabled && c.id === "brightness-card"))
          return;
      }
      showOSD(OSD.Type.Brightness);
    }

    // Check if a specific OSD type is enabled
    function isTypeEnabled(type) {
      const enabledTypes = Settings.data.osd.enabledTypes || [];
      // If enabledTypes is empty, no types are enabled (no OSD will be shown)
      if (enabledTypes.length === 0)
        return false;
      return enabledTypes.includes(type);
    }

    // OSD Display Control
    function showOSD(type) {
      // Ignore all OSD requests during startup period
      if (!startupComplete)
        return;

      // Check if this OSD type is enabled
      if (!isTypeEnabled(type))
        return;

      // Suppress Audio OSD if Audio Panel or Control Center (with audio card) is open
      if (type === OSD.Type.Volume || type === OSD.Type.InputVolume) {
        var audioPanel = PanelService.getPanel("audioPanel", root.modelData);
        if (audioPanel && audioPanel.isPanelOpen)
          return;
        var controlCenterPanel = PanelService.getPanel("controlCenterPanel", root.modelData);
        if (controlCenterPanel && controlCenterPanel.isPanelOpen) {
          var cards = Settings.data.controlCenter.cards || [];
          if (cards.some(c => c.enabled && c.id === "audio-card"))
            return;
        }
      }

      currentOSDType = type;

      if (!root.active) {
        root.active = true;
      }

      if (root.item) {
        root.item.showOSD();
      } else {
        Qt.callLater(() => {
          if (root.item)
            root.item.showOSD();
        });
      }
    }

    function hideOSD() {
      if (root.item?.osdItem) {
        root.item.osdItem.hideImmediately();
      } else if (root.active) {
        root.active = false;
      }
    }

    // AudioService monitoring
    Connections {
      target: AudioService

      function onVolumeChanged() {
        showOSD(OSD.Type.Volume);
      }

      function onVolumeAtMaximum() {
        showOSD(OSD.Type.Volume);
      }

      function onVolumeAtMinimum() {
        showOSD(OSD.Type.Volume);
      }

      function onMutedChanged() {
        if (AudioService.consumeOutputOSDSuppression())
          return;
        showOSD(OSD.Type.Volume);
      }

      function onInputVolumeChanged() {
        if (suppressInputOSD)
          return;
        if (AudioService.hasInput)
          showOSD(OSD.Type.InputVolume);
      }

      function onInputMutedChanged() {
        if (suppressInputOSD)
          return;
        if (!AudioService.hasInput)
          return;
        if (AudioService.consumeInputOSDSuppression())
          return;
        showOSD(OSD.Type.InputVolume);
      }

      // Refresh OSD when device changes to ensure correct volume is displayed
      function onSinkChanged() {
        suppressInputOSD = true;
        inputSuppressionTimer.restart();
        // If volume OSD is currently showing, refresh it to show new device's volume
        if (root.currentOSDType === OSD.Type.Volume) {
          Qt.callLater(() => {
            showOSD(OSD.Type.Volume);
          });
        }
      }

      function onSourceChanged() {
        // If input volume OSD is currently showing, refresh it to show new device's volume
        if (root.currentOSDType === OSD.Type.InputVolume) {
          Qt.callLater(() => {
            showOSD(OSD.Type.InputVolume);
          });
        }
      }
    }

    NosdSubscription {
      topics: ["hardware.lockkeys"]
      active: root.lockKeyOSDEnabled
    }

    Connections {
      target: NosdCore.topic("hardware.brightness")
      function onRevChanged() {
        Qt.callLater(() => root.handleBrightnessTopicChange());
      }
    }

    Connections {
      target: NosdCore.topic("hardware.lockkeys")
      function onRevChanged() {
        Qt.callLater(() => root.handleLockKeyTopicChange());
      }
    }

    onLockKeyOSDEnabledChanged: root.syncLockKeyBaseline()
    Component.onCompleted: {
      root.syncLockKeyBaseline();
      root.syncBrightnessBaseline();
    }

    // Startup timer - enable OSD after 2 seconds
    Timer {
      id: startupTimer
      interval: 2000
      running: true
      onTriggered: {
        root.startupComplete = true;
      }
    }

    // Timer to reset the input volume OSD suppression
    Timer {
      id: inputSuppressionTimer
      interval: 300
      repeat: false
      onTriggered: root.suppressInputOSD = false
    }

    // Visual Component
    sourceComponent: PanelWindow {
      id: panel
      screen: root.liveScreen

      // Position configuration
      readonly property string location: Settings.data.osd?.location || "bottom_center"
      readonly property bool isTop: location === "top" || location.startsWith("top")
      readonly property bool isBottom: location === "bottom" || location.startsWith("bottom")
      readonly property bool isLeft: location.includes("_left") || location === "left"
      readonly property bool isRight: location.includes("_right") || location === "right"
      readonly property bool verticalMode: location === "left" || location === "right"

      // DDE default: tile horizontally centred, its bottom edge 180 px above the
      // screen bottom (dde-osd/container.cpp moveToCenter / setWaylandAnimationOffset).
      readonly property bool ddeBottomCenter: location === "bottom_center"

      // Hidden text element for measuring lock key text width; must match
      // lockKeyLabel's font (§1.5: UI font + tnum), not fontFixed.
      NText {
        id: lockKeyTextMetrics
        visible: false
        text: root.getDisplayPercentage()
        pointSize: Style.fontSizeS
        numeric: true
        elide: Text.ElideNone
        wrapMode: Text.NoWrap
      }

      // Dimensions
      readonly property bool isShortMode: root.currentOSDType === OSD.Type.LockKey
      readonly property int longHWidth: Math.round(320 * Style.uiScaleRatio)
      readonly property int longHHeight: Math.round(72 * Style.uiScaleRatio)
      readonly property int shortHWidth: Math.round(180 * Style.uiScaleRatio)
      readonly property int longVWidth: Math.round(80 * Style.uiScaleRatio)
      readonly property int longVHeight: Math.round(280 * Style.uiScaleRatio)
      readonly property int shortVHeight: Math.round(180 * Style.uiScaleRatio)

      // Dynamic width for horizontal lock keys based on text length
      // Explicitly bind to contentWidth to ensure reactivity
      readonly property int lockKeyHWidth: {
        if (root.currentOSDType !== OSD.Type.LockKey || verticalMode) {
          return shortHWidth;
        }
        const text = root.getDisplayPercentage();
        if (!text) {
          return shortHWidth;
        }
        // Access contentWidth to create binding dependency
        const textWidth = Math.ceil(lockKeyTextMetrics.contentWidth || 0);
        if (textWidth === 0) {
          // Fallback: estimate based on text length if measurement not ready
          const fontSize = Style.fontSizeS * Settings.data.ui.fontDefaultScale * Style.uiScaleRatio;
          const estimatedWidth = text.length * fontSize * 0.6;
          const iconWidth = Style.fontSizeXL * Style.uiScaleRatio;
          const margins = Style.margin2L;
          const spacing = Style.marginM;
          const bgMargins = Style.margin2M * 1.5;
          return Math.max(shortHWidth, Math.round((estimatedWidth + iconWidth + margins + spacing + bgMargins) * 1.1));
        }
        const iconWidth = Style.fontSizeXL * Style.uiScaleRatio;
        const margins = Style.margin2L; // Left and right content margins
        const spacing = Style.marginM; // Spacing between icon and text
        const bgMargins = Style.margin2M * 1.5; // Background margins
        const totalWidth = textWidth + iconWidth + margins + spacing + bgMargins;
        // Ensure minimum width and add some buffer
        return Math.max(shortHWidth, Math.round(totalWidth * 1.1));
      }

      // Dynamic height for vertical lock keys based on text length
      readonly property int lockKeyVHeight: {
        if (root.currentOSDType !== OSD.Type.LockKey || !verticalMode) {
          return shortVHeight;
        }
        const text = root.getDisplayPercentage();
        const charCount = text ? text.length : 0;
        if (charCount === 0) {
          return shortVHeight;
        }
        // Calculate height: font size * char count + margins + icon space
        // Font size M (11pt) scaled, plus some spacing between chars
        const fontSize = Style.fontSizeS * Settings.data.ui.fontDefaultScale * Style.uiScaleRatio;
        const charHeight = fontSize * 1.3; // Add 30% for line height (matches Layout.preferredHeight)
        const textHeight = charCount * charHeight;
        // Background margins (Style.marginM * 1.5 * 2 for top and bottom)
        const bgMargins = Style.marginM * 1.5 * 2;
        // Content margins (Style.margin2L for top and bottom)
        const contentMargins = Style.margin2L;
        // Icon size: fontSizeXL scaled, with extra space for icon rendering and padding
        const iconSize = Style.fontSizeXL * Style.uiScaleRatio * 1.8; // Add 80% for icon rendering and padding
        // Spacing between text and icon (Style.marginM for lock keys)
        const textIconSpacing = Style.marginM;
        // Add extra buffer to ensure everything fits comfortably
        const buffer = Style.marginL;
        const totalHeight = textHeight + bgMargins + contentMargins + iconSize + textIconSpacing + buffer;
        // Ensure minimum height and add some padding for safety
        return Math.max(shortVHeight, Math.round(totalHeight * 1.1));
      }

      // DDE: tile bottom edge 180 px above the screen bottom (container.cpp
      // moveToCenter). `bottom_center` is the "bottom" location with that
      // offset; bare "bottom" keeps the generic margin.
      readonly property int osdBottomOffset: Math.round(Style.osdBottomOffset * Style.uiScaleRatio)

      anchors.top: isTop
      anchors.bottom: isBottom
      anchors.left: isLeft
      anchors.right: isRight

      function calculateMargin(isAnchored, position) {
        if (!isAnchored)
          return 0;

        // Space each edge must keep clear of the shell strip occupying it
        // — bar window or floating fashion dock, float margin and framed
        // ring band included (BarService.edgeClearance).
        return Style.marginM + BarService.edgeClearance(root.modelData?.name, position);
      }

      margins.top: calculateMargin(anchors.top, "top")
      margins.bottom: (isBottom ? Math.max(calculateMargin(anchors.bottom, "bottom"), ddeBottomCenter ? osdBottomOffset : 0) : 0)
      margins.left: calculateMargin(anchors.left, "left")
      margins.right: calculateMargin(anchors.right, "right")

      implicitWidth: Math.max(Style.osdTileSize, verticalMode ? longVWidth : (isShortMode ? lockKeyHWidth : Style.osdTileSize))
      implicitHeight: Math.max(Style.osdTileSize, verticalMode ? longVHeight : Style.osdTileSize)
      color: "transparent"

      WlrLayershell.namespace: "nosdshell-osd-" + (screen?.name || "unknown")
      WlrLayershell.keyboardFocus: WlrKeyboardFocus.None
      WlrLayershell.layer: Settings.data.osd?.overlayLayer ? WlrLayer.Overlay : WlrLayer.Top
      WlrLayershell.exclusionMode: ExclusionMode.Ignore

      // Click-through — OSD is display-only, no input needed
      mask: Region {}

      // The tile publishes its own blur region — maskTransient assumes a
      // blurred backdrop (DESIGN §1.2). slideY carries the show/hide
      // Translate sentinel; the region detaches while the tile is hidden.
      BackgroundEffect.blurRegion: osdBlur.region

      NSurfaceRegion {
        id: osdBlur
        trackedItem: tile
        // The tile scales with osdItem (enterScaleAnim). The mapped rect
        // only rebuilds when watch changes, and the corner radius is in
        // surface pixels so it scales with the plate.
        radius: Math.round(Style.radiusLarge * osdItem.scale)
        slideY: osdItem.slideOffset
        watch: osdItem.scale
        activeWhen: Colors.blurActive && osdItem.visible
      }

      Item {
        id: osdItem
        anchors.fill: parent
        visible: false
        opacity: 0

        // DESIGN §1.7 motionOsdIn / motionOsdOut: rise osdEnterOffset px and
        // grow from bubbleEnterScale on "enter"; leave faster on "fall",
        // dropping osdExitOffset px (dde-osd/container.cpp
        // startWaylandAnimation gives the direction and distances).
        //
        // Lifecycle: hidden → pending (show-delay) → shown → hiding →
        // hidden, owned by `lifecycle` below. _hiding stays as the
        // in/out anim-curve selector — now a projection of the phase.
        readonly property bool _hiding: lifecycle.is("hiding")
        // Set by show() when a re-show interrupts the exit animation:
        // pending → shown then resumes from the current values instead of
        // replaying the entry (the "pending" hop hides the hiding origin
        // from previous, so it is carried here explicitly).
        property bool _resumePending: false
        transformOrigin: Item.Bottom

        Behavior on opacity {
          NAnim {
            duration: osdItem._hiding ? Style.motionOsdOut : Style.motionOsdIn
            curve: osdItem._hiding ? "fall" : "enter"
          }
        }

        property real slideOffset: 0
        transform: Translate {
          y: osdItem.slideOffset
        }
        Behavior on slideOffset {
          NAnim {
            duration: osdItem._hiding ? Style.motionOsdOut : Style.motionOsdIn
            curve: osdItem._hiding ? "fall" : "enter"
          }
        }

        // Explicit entry anims: writing slideOffset=12 then 0 inside one JS
        // tick would animate 0→0 (Behavior reads the value at write time), and
        // deferring the "to" write would only travel whatever the first anim
        // had already covered. from/to give the full excursion.
        NAnim {
          id: enterSlideAnim
          target: osdItem
          property: "slideOffset"
          from: Style.osdEnterOffset
          to: 0
          duration: Style.motionOsdIn
          curve: "enter"
        }
        NAnim {
          id: enterFadeAnim
          target: osdItem
          property: "opacity"
          from: 0
          to: 1
          duration: Style.motionOsdIn
          curve: "enter"
        }
        NAnim {
          id: enterScaleAnim
          target: osdItem
          property: "scale"
          from: Style.bubbleEnterScale
          to: 1
          duration: Style.motionOsdIn
          curve: "enter"
        }

        // The timers the lifecycle used to scatter across the item —
        // autoHide on shown, the outro unmap on hiding, the 30 ms layout
        // settle delay on pending — are the machine's per-state timeouts
        // now: leaving a phase disarms them, so a stale showDelayTimer can
        // no longer resurrect an item that hide() already parked.
        NStateMachine {
          id: lifecycle
          name: "osd@" + (root.liveScreen?.name || "?")
          states: ["hidden", "pending", "shown", "hiding"]
          state: "hidden"
          transitions: ({
                          "hidden": ["pending"],
                          "pending": ["shown", "hiding", "hidden"],
                          "shown": ["hiding", "pending", "hidden"],
                          "hiding": ["pending", "hidden"]
                        })
          timeouts: ({
                       "pending": [
                         {
                           "after": 30,
                           "to": "shown"
                         }
                       ],
                       "shown": [
                         {
                           "after": function () {
                             return Settings.data.osd.autoHideMs;
                           },
                           "to": "hiding"
                         }
                       ],
                       "hiding": [
                         {
                           "after": function () {
                             return Style.motionOsdOut;
                           },
                           "to": "hidden"
                         }
                       ]
                     })
          onEntered: state => {
            if (state === "shown")
              osdItem._enterShown();
            else if (state === "hiding")
              osdItem._enterHiding();
            else if (state === "hidden")
              osdItem._enterHidden();
          }
        }

        Rectangle {
          id: tile
          anchors.centerIn: parent
          width: Style.osdTileSize
          height: Style.osdTileSize
          radius: Style.radiusLarge
          color: Colors.maskTransient
          border.color: Colors.borderTransient
          border.width: Style.borderS

          // ---- progress types: volume / input volume / brightness ----
          // Absolute positioning: DDE draws the glyph at a fixed offset from the
          // tile top and the bar at a fixed offset (dde-osd/common.cpp
          // DrawImage / DrawProgressBar), so no layout pass can shift them.
          NIcon {
            id: osdGlyph
            anchors.horizontalCenter: parent.horizontalCenter
            y: Style.osdIconOffsetWithProgress
            visible: root.currentOSDType !== OSD.Type.LockKey
            icon: root.getIcon()
            color: root.getIconColor()
            pointSize: Style.osdIconSize
          }

          Rectangle {
            id: progressTrack
            anchors.horizontalCenter: parent.horizontalCenter
            y: Style.osdProgressOffset
            visible: root.currentOSDType !== OSD.Type.LockKey
            width: Style.osdProgressWidth
            height: Style.osdProgressHeight
            radius: Style.osdProgressHeight / 2
            color: Colors.onTransientTrack

            Rectangle {
              anchors.left: parent.left
              anchors.top: parent.top
              anchors.bottom: parent.bottom
              width: parent.width * Math.min(1.0, root.getCurrentValue() / root.getMaxValue())
              radius: parent.radius
              color: Colors.onTransient
              // DDE updates the OSD value bar without tweening
              // (dde-osd/manager.cpp updateUI → direct repaint).
            }

            // Overdrive graduation: two 1x5 tick marks at the 2/3 point of
            // the track (dde-osd/common.cpp DrawVolumeGraduation).
            Rectangle {
              visible: Settings.data.audio.volumeOverdrive && (root.currentOSDType === OSD.Type.Volume || root.currentOSDType === OSD.Type.InputVolume)
              x: parent.width * (1.0 / 1.5)
              y: -8
              width: Style.osdTickWidth
              height: Style.osdTickHeight
              color: Colors.onTransientTick
            }

            Rectangle {
              visible: Settings.data.audio.volumeOverdrive && (root.currentOSDType === OSD.Type.Volume || root.currentOSDType === OSD.Type.InputVolume)
              x: parent.width * (1.0 / 1.5)
              y: parent.height + 3
              width: Style.osdTickWidth
              height: Style.osdTickHeight
              color: Colors.onTransientTick
            }
          }

          // ---- lock key: glyph + text, no progress ----
          NIcon {
            id: lockKeyGlyph
            anchors.horizontalCenter: parent.horizontalCenter
            y: Style.osdIconOffsetWithText
            visible: root.currentOSDType === OSD.Type.LockKey
            icon: root.getIcon()
            color: root.getIconColor()
            pointSize: Style.osdIconSize
          }

          NText {
            id: lockKeyLabel
            anchors.horizontalCenter: parent.horizontalCenter
            y: Style.osdIconOffsetWithText + Style.fontSizeXL * Style.uiScaleRatio + Style.marginS
            visible: root.currentOSDType === OSD.Type.LockKey
            text: root.getDisplayPercentage()
            color: Colors.onTransient
            pointSize: Style.fontSizeS
            numeric: true
            elide: Text.ElideNone
            horizontalAlignment: Text.AlignHCenter
          }
        }

        // Shadow: must not inflate the window. autoPaddingEnabled grows the
        // shadow item past the tile, which would push the panel surface past
        // 140x140 and scale the whole tile; keep it at the tile's own geometry.
        // Sibling of its source, declared after it — inside the tile the layer
        // would sample its own output and feed back (same pattern as Toast.qml).
        NDropShadow {
          x: tile.x
          y: tile.y
          width: tile.width
          height: tile.height
          source: tile
          autoPaddingEnabled: false
          shadow: Style.shadowOsd
        }

        // The "pending" state's 30 ms delay exists to let the layout settle
        // after activation — without it the percentage text renders outside
        // the box on first show.
        function show() {
          _resumePending = lifecycle.is("hiding");
          // force: a re-show during pending re-enters it, restarting the
          // 30 ms settle delay like showDelayTimer.start() used to.
          lifecycle.transition("pending", true);
        }

        function hide() {
          lifecycle.transition("hiding");
        }

        function hideImmediately() {
          enterSlideAnim.stop();
          enterFadeAnim.stop();
          enterScaleAnim.stop();
          osdItem.scale = 1;
          osdItem.opacity = 0;
          lifecycle.transition("hidden", true);
        }

        function _enterShown() {
          visible = true;
          if (_resumePending) {
            // Mid-exit: fade/slide back from wherever it is instead of
            // replaying the entry (upstream: Behavior animates the current
            // value to 1, so a re-show never re-pops).
            _resumePending = false;
            opacity = 1;
            slideOffset = 0;
            return;
          }
          // Already visible or mid-entry: values refresh through bindings —
          // only the auto-hide timeout re-armed (dde-osd manager.cpp updateUI).
          if (enterFadeAnim.running || opacity > 0)
            return;
          slideOffset = Style.osdEnterOffset;
          opacity = 0;
          enterSlideAnim.restart();
          enterFadeAnim.restart();
          enterScaleAnim.restart();
        }

        function _enterHiding() {
          _resumePending = false;
          enterSlideAnim.stop();
          enterFadeAnim.stop();
          enterScaleAnim.stop();
          opacity = 0;
          slideOffset = Style.osdExitOffset;
        }

        function _enterHidden() {
          visible = false;
          root.currentOSDType = -1;
          root.lastLockKeyChanged = "";
          root.active = false;
        }
      }

      function showOSD() {
        osdItem.show();
      }
    }
  }
}

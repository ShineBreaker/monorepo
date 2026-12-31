import Nosd.Core 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Effects
import Quickshell
import Quickshell.Wayland
import "Backgrounds" as Backgrounds

import qs.Commons

// All panels
import qs.Modules.Bar
import qs.Modules.Bar.Extras
import qs.Modules.Panels.Audio
import qs.Modules.Panels.Battery
import qs.Modules.Panels.Bluetooth
import qs.Modules.Panels.Brightness
import qs.Modules.Panels.Clock
import qs.Modules.Panels.ControlCenter
import qs.Modules.Panels.Launcher
import qs.Modules.Panels.Media
import qs.Modules.Panels.Network
import qs.Modules.Panels.SessionMenu
import qs.Modules.Panels.Settings
import qs.Modules.Panels.SetupWizard
import qs.Modules.Panels.SystemStats
import qs.Modules.Panels.Tray
import qs.Modules.Panels.UsbDrive
import qs.Modules.Panels.Wallpaper
import qs.Services.Debug
import qs.Services.Power
import qs.Services.UI
import qs.Widgets

/**
* MainScreen - Single PanelWindow per screen that manages all panels and the bar
*/
PanelWindow {
  id: root

  // Scene forensics root: `qs ipc call debug tree main-<screen>` / hit tests.
  property string _dbgName: ""
  Component.onDestruction: {
    if (root._dbgName !== "")
      DebugService.unregisterRoot(root._dbgName);
  }
  onScreenChanged: {
    if (root._dbgName !== "")
      DebugService.unregisterRoot(root._dbgName);
    if (screen && screen.name) {
      root._dbgName = "main-" + screen.name;
      DebugService.registerRoot(root._dbgName, root);
    }
  }

  Component.onCompleted: {
    if (screen && screen.name) {
      root._dbgName = "main-" + screen.name;
      DebugService.registerRoot(root._dbgName, root);
    }
    Logger.d("MainScreen", "Initialized for screen:", screen?.name, "- Dimensions:", screen?.width, "x", screen?.height, "- Position:", screen?.x, ",", screen?.y);
  }

  WlrLayershell.layer: WlrLayer.Top
  WlrLayershell.namespace: "nosdshell-background-" + (screen?.name || "unknown")
  WlrLayershell.exclusionMode: ExclusionMode.Ignore // Don't reserve space - BarExclusionZone handles that
  WlrLayershell.keyboardFocus: {
    // No panel open anywhere: no keyboard focus needed
    if (!root.isAnyPanelOpen) {
      return WlrKeyboardFocus.None;
    }
    // Panel open on THIS screen: use panel's preferred focus mode
    if (root.isPanelOpen) {
      // A hosted modal lives on the popup-menu surface. Exclusive here would
      // keep Esc (and typing) on the panel, which closes the panel and
      // leaves the modal on screen. Yield so that surface can take the keys.
      if (PanelService.screenHasDialog(root.screen))
        return WlrKeyboardFocus.OnDemand;
      return PanelService.openedPanel.exclusiveKeyboard ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.OnDemand;
    }
    // Panel open on ANOTHER screen: OnDemand allows receiving pointer events for click-to-close
    return WlrKeyboardFocus.OnDemand;
  }

  anchors {
    top: true
    bottom: true
    left: true
    right: true
  }

  // Desktop dimming when panels are open
  property real dimmerOpacity: Settings.data.general.dimmerOpacity
  property bool isPanelOpen: (PanelService.openedPanel !== null) && (PanelService.openedPanel.screen?.name === screen?.name)
  property bool isPanelClosing: (PanelService.openedPanel !== null) && PanelService.openedPanel.isClosing
  property bool isAnyPanelOpen: PanelService.openedPanel !== null

  color: {
    if (dimmerOpacity > 0 && isPanelOpen && !isPanelClosing && (PanelService.openedPanel.dimsBackground ?? true)) {
      return Qt.alpha(Colors.veilWallpaper, dimmerOpacity);
    }
    return "transparent";
  }

  Behavior on color {
    enabled: !PanelService.closedImmediately
    // DESIGN §1.7 motionScrim: the dimmer behind a panel fades like the CDS
    // dialog backdrop (ConfirmationDialog.tsx:79) and clears with the
    // panel's own exit.
    NColorAnim {
      duration: isPanelClosing ? Style.motionPopupOut : Style.motionScrim
      curve: "cssEaseOut"
    }
  }

  // Reset closedImmediately flag after color change is applied
  onColorChanged: {
    if (PanelService.closedImmediately) {
      PanelService.closedImmediately = false;
    }
  }

  // Check if bar should be visible on this screen
  readonly property bool barShouldShow: {
    // Check global bar visibility (includes overview state and dock mode)
    if (!BarService.effectivelyVisible)
      return false;

    return BarService.hasBarOnScreen(screen?.name || "");
  }

  // Make everything click-through except bar
  mask: Region {
    id: clickableMask

    // Cover entire window (everything is masked/click-through)
    x: 0
    y: 0
    width: root.width
    height: root.height
    intersection: Intersection.Xor

    // Only include regions that are actually needed
    // panelRegions is handled by PanelService, bar is local to this screen
    regions: [barMaskRegion, backgroundMaskRegion]

    // Bar region - subtract bar area from mask (only if bar should be shown on this screen)
    Region {
      id: barMaskRegion

      readonly property bool isFramed: Settings.getEffectiveBarType() === "framed"
      readonly property real barThickness: Style.barHeight
      readonly property real frameThickness: Settings.data.bar.frameThickness
      readonly property string barPos: Settings.getBarPositionForScreen(root.screen?.name) || "top"
      // A floating framed ring is inset by the float margins on all sides
      readonly property real barMarginH: barPlaceholder.barMarginH
      readonly property real barMarginV: barPlaceholder.barMarginV

      // Bar / Frame Mask
      Region {
        // Mode: Simple or Floating
        x: barPlaceholder.x
        y: barPlaceholder.y
        width: (!barMaskRegion.isFramed && root.barShouldShow) ? barPlaceholder.width : 0
        height: (!barMaskRegion.isFramed && root.barShouldShow) ? barPlaceholder.height : 0
        intersection: Intersection.Subtract
      }

      // Mode: Framed - 4 sides
      Region {
        // Top side
        Region {
          x: barMaskRegion.barMarginH
          y: barMaskRegion.barMarginV
          width: (barMaskRegion.isFramed && root.barShouldShow) ? root.width - barMaskRegion.barMarginH * 2 : 0
          height: (barMaskRegion.isFramed && root.barShouldShow) ? (barMaskRegion.barPos === "top" ? barMaskRegion.barThickness : barMaskRegion.frameThickness) : 0
          intersection: Intersection.Subtract
        }

        // Bottom side
        Region {
          x: barMaskRegion.barMarginH
          y: (barMaskRegion.isFramed && root.barShouldShow) ? (root.height - barMaskRegion.barMarginV - (barMaskRegion.barPos === "bottom" ? barMaskRegion.barThickness : barMaskRegion.frameThickness)) : 0
          width: (barMaskRegion.isFramed && root.barShouldShow) ? root.width - barMaskRegion.barMarginH * 2 : 0
          height: (barMaskRegion.isFramed && root.barShouldShow) ? (barMaskRegion.barPos === "bottom" ? barMaskRegion.barThickness : barMaskRegion.frameThickness) : 0
          intersection: Intersection.Subtract
        }

        // Left side
        Region {
          x: barMaskRegion.barMarginH
          y: barMaskRegion.barMarginV
          width: (barMaskRegion.isFramed && root.barShouldShow) ? (barMaskRegion.barPos === "left" ? barMaskRegion.barThickness : barMaskRegion.frameThickness) : 0
          height: (barMaskRegion.isFramed && root.barShouldShow) ? root.height - barMaskRegion.barMarginV * 2 : 0
          intersection: Intersection.Subtract
        }

        // Right side
        Region {
          x: (barMaskRegion.isFramed && root.barShouldShow) ? (root.width - barMaskRegion.barMarginH - (barMaskRegion.barPos === "right" ? barMaskRegion.barThickness : barMaskRegion.frameThickness)) : 0
          y: barMaskRegion.barMarginV
          width: (barMaskRegion.isFramed && root.barShouldShow) ? (barMaskRegion.barPos === "right" ? barMaskRegion.barThickness : barMaskRegion.frameThickness) : 0
          height: (barMaskRegion.isFramed && root.barShouldShow) ? root.height - barMaskRegion.barMarginV * 2 : 0
          intersection: Intersection.Subtract
        }
      }
    }

    // Background region for click-to-close - reactive sizing
    // Uses isAnyPanelOpen so clicking on any screen's background closes the panel.
    // Launcher windows are standalone layer surfaces on Top, so while one is
    // open the wallpaper must also accept input for the dismiss MouseArea below.
    Region {
      id: backgroundMaskRegion
      x: 0
      y: 0
      width: (root.isAnyPanelOpen || LauncherState.anyOpen) ? root.width : 0
      height: (root.isAnyPanelOpen || LauncherState.anyOpen) ? root.height : 0
      intersection: Intersection.Subtract
    }
  }

  // Blur behind the bar and open panels — attached to PanelWindow (required by BackgroundEffect API)
  // DESIGN §1.2: only request compositor blur when it is actually available.
  // While the bar is fully hidden and no panel is open (e.g. an active
  // fullscreen window) the region is detached — NSurfaceRegion's activeWhen
  // swaps in the empty object so a stale band can't keep blurring where the
  // bar used to be. Colors.blurActive rides the same object-swap: assigning
  // null here would replay the unreliable null→object rebind trap.
  BackgroundEffect.blurRegion: screenBlurRegion.region
  NSurfaceRegion {
    id: screenBlurRegion

    activeWhen: Colors.blurActive && (!barPlaceholder.effectivelyHidden || root.isAnyPanelOpen)
    activeRegion: mainScreenBlurTree

    Region {
      id: mainScreenBlurTree

      // ── Non-framed bar (simple/floating): single rectangle with bar corner states ──
      Region {
        x: (!barPlaceholder.isFramed && root.barShouldShow && !barPlaceholder.effectivelyHidden) ? barPlaceholder.x : 0
        y: (!barPlaceholder.isFramed && root.barShouldShow && !barPlaceholder.effectivelyHidden) ? barPlaceholder.y : 0
        width: (!barPlaceholder.isFramed && root.barShouldShow && !barPlaceholder.effectivelyHidden) ? barPlaceholder.width : 0
        height: (!barPlaceholder.isFramed && root.barShouldShow && !barPlaceholder.effectivelyHidden) ? barPlaceholder.height : 0
        radius: Style.radiusWindow
        topLeftRadius: Backgrounds.ShapeCornerHelper.getRegionRadius(barPlaceholder.topLeftCornerState, Style.radiusWindow)
        topRightRadius: Backgrounds.ShapeCornerHelper.getRegionRadius(barPlaceholder.topRightCornerState, Style.radiusWindow)
        bottomLeftRadius: Backgrounds.ShapeCornerHelper.getRegionRadius(barPlaceholder.bottomLeftCornerState, Style.radiusWindow)
        bottomRightRadius: Backgrounds.ShapeCornerHelper.getRegionRadius(barPlaceholder.bottomRightCornerState, Style.radiusWindow)
      }

      // ── Framed bar: frame rect minus rounded hole ──
      Region {
        x: (barPlaceholder.isFramed && root.barShouldShow && !barPlaceholder.effectivelyHidden) ? barPlaceholder.barMarginH : 0
        y: (barPlaceholder.isFramed && root.barShouldShow && !barPlaceholder.effectivelyHidden) ? barPlaceholder.barMarginV : 0
        width: (barPlaceholder.isFramed && root.barShouldShow && !barPlaceholder.effectivelyHidden) ? root.width - barPlaceholder.barMarginH * 2 : 0
        height: (barPlaceholder.isFramed && root.barShouldShow && !barPlaceholder.effectivelyHidden) ? root.height - barPlaceholder.barMarginV * 2 : 0
        radius: barPlaceholder.barFloating ? Style.radiusWindow : 0

        Region {
          intersection: Intersection.Subtract
          x: backgroundBlur.frameHoleX
          y: backgroundBlur.frameHoleY
          width: backgroundBlur.frameHoleX2 - backgroundBlur.frameHoleX
          height: backgroundBlur.frameHoleY2 - backgroundBlur.frameHoleY
          radius: backgroundBlur.frameR
        }
      }

      // ── Panel blur regions ──
      // Opening panel
      Region {
        x: backgroundBlur.panelBg ? Math.round(backgroundBlur.panelBg.x) : 0
        y: backgroundBlur.panelBg ? Math.round(backgroundBlur.panelBg.y) : 0
        width: backgroundBlur.panelBg ? Math.round(backgroundBlur.panelBg.width) : 0
        height: backgroundBlur.panelBg ? Math.round(backgroundBlur.panelBg.height) : 0
        radius: Style.radiusWindow
        topLeftRadius: Backgrounds.ShapeCornerHelper.getRegionRadius(backgroundBlur.panelBg ? backgroundBlur.panelBg.topLeftCornerState : 0, Style.radiusWindow)
        topRightRadius: Backgrounds.ShapeCornerHelper.getRegionRadius(backgroundBlur.panelBg ? backgroundBlur.panelBg.topRightCornerState : 0, Style.radiusWindow)
        bottomLeftRadius: Backgrounds.ShapeCornerHelper.getRegionRadius(backgroundBlur.panelBg ? backgroundBlur.panelBg.bottomLeftCornerState : 0, Style.radiusWindow)
        bottomRightRadius: Backgrounds.ShapeCornerHelper.getRegionRadius(backgroundBlur.panelBg ? backgroundBlur.panelBg.bottomRightCornerState : 0, Style.radiusWindow)
      }

      // Closing panel (coexists with opening panel during transition)
      Region {
        x: backgroundBlur.closingPanelBg ? Math.round(backgroundBlur.closingPanelBg.x) : 0
        y: backgroundBlur.closingPanelBg ? Math.round(backgroundBlur.closingPanelBg.y) : 0
        width: backgroundBlur.closingPanelBg ? Math.round(backgroundBlur.closingPanelBg.width) : 0
        height: backgroundBlur.closingPanelBg ? Math.round(backgroundBlur.closingPanelBg.height) : 0
        radius: Style.radiusWindow
        topLeftRadius: Backgrounds.ShapeCornerHelper.getRegionRadius(backgroundBlur.closingPanelBg ? backgroundBlur.closingPanelBg.topLeftCornerState : 0, Style.radiusWindow)
        topRightRadius: Backgrounds.ShapeCornerHelper.getRegionRadius(backgroundBlur.closingPanelBg ? backgroundBlur.closingPanelBg.topRightCornerState : 0, Style.radiusWindow)
        bottomLeftRadius: Backgrounds.ShapeCornerHelper.getRegionRadius(backgroundBlur.closingPanelBg ? backgroundBlur.closingPanelBg.bottomLeftCornerState : 0, Style.radiusWindow)
        bottomRightRadius: Backgrounds.ShapeCornerHelper.getRegionRadius(backgroundBlur.closingPanelBg ? backgroundBlur.closingPanelBg.bottomRightCornerState : 0, Style.radiusWindow)
      }
    }
  }

  // --------------------------------------
  // Container for all UI elements
  Item {
    id: container
    width: root.width
    height: root.height

    // Unified backgrounds container / unified shadow system
    // Renders all bar and panel backgrounds as ShapePaths within a single Shape
    // This allows the shadow effect to apply to all backgrounds in one render pass
    Backgrounds.AllBackgrounds {
      id: unifiedBackgrounds
      anchors.fill: parent
      bar: barPlaceholder.barItem || null
      windowRoot: root
      z: 0 // Behind all content
    }

    // Background MouseArea for closing panels when clicking outside
    // Uses isAnyPanelOpen so clicking on any screen's background closes the panel
    MouseArea {
      anchors.fill: parent
      enabled: root.isAnyPanelOpen || LauncherState.anyOpen
      acceptedButtons: Qt.LeftButton | Qt.RightButton | Qt.MiddleButton
      onClicked: mouse => {
        if (PanelService.openedPanel) {
          PanelService.openedPanel.close();
        }
        // The launcher windows are standalone layer surfaces, not
        // openedPanel — a desktop click must retract them too.
        if (LauncherState.anyOpen) {
          LauncherState.close(null);
        }
      }
      z: 0 // Behind panels and bar
    }

    // ---------------------------------------
    // All panels: lazy Loader slots (PanelService factories)
    // ---------------------------------------
    LazyPanelSlot {
      panelName: "audioPanel"
      screen: root.screen
      panelComponent: Component {
        AudioPanel {
          objectName: "audioPanel-" + (root.screen?.name || "unknown")
          screen: root.screen
        }
      }
    }

    LazyPanelSlot {
      panelName: "mediaPlayerPanel"
      screen: root.screen
      panelComponent: Component {
        MediaPlayerPanel {
          objectName: "mediaPlayerPanel-" + (root.screen?.name || "unknown")
          screen: root.screen
        }
      }
    }

    LazyPanelSlot {
      panelName: "batteryPanel"
      screen: root.screen
      panelComponent: Component {
        BatteryPanel {
          objectName: "batteryPanel-" + (root.screen?.name || "unknown")
          screen: root.screen
        }
      }
    }

    LazyPanelSlot {
      panelName: "bluetoothPanel"
      screen: root.screen
      panelComponent: Component {
        BluetoothPanel {
          objectName: "bluetoothPanel-" + (root.screen?.name || "unknown")
          screen: root.screen
        }
      }
    }

    LazyPanelSlot {
      panelName: "brightnessPanel"
      screen: root.screen
      panelComponent: Component {
        BrightnessPanel {
          objectName: "brightnessPanel-" + (root.screen?.name || "unknown")
          screen: root.screen
        }
      }
    }

    LazyPanelSlot {
      panelName: "controlCenterPanel"
      screen: root.screen
      panelComponent: Component {
        ControlCenterPanel {
          objectName: "controlCenterPanel-" + (root.screen?.name || "unknown")
          screen: root.screen
        }
      }
    }

    LazyPanelSlot {
      panelName: "clockPanel"
      screen: root.screen
      panelComponent: Component {
        ClockPanel {
          objectName: "clockPanel-" + (root.screen?.name || "unknown")
          screen: root.screen
        }
      }
    }

    LazyPanelSlot {
      panelName: "sessionMenuPanel"
      screen: root.screen
      panelComponent: Component {
        SessionMenu {
          objectName: "sessionMenuPanel-" + (root.screen?.name || "unknown")
          screen: root.screen
        }
      }
    }

    LazyPanelSlot {
      panelName: "settingsPanel"
      screen: root.screen
      panelComponent: Component {
        SettingsPanel {
          objectName: "settingsPanel-" + (root.screen?.name || "unknown")
          screen: root.screen
        }
      }
    }

    LazyPanelSlot {
      panelName: "setupWizardPanel"
      screen: root.screen
      panelComponent: Component {
        SetupWizard {
          objectName: "setupWizardPanel-" + (root.screen?.name || "unknown")
          screen: root.screen
        }
      }
    }

    LazyPanelSlot {
      panelName: "trayDrawerPanel"
      screen: root.screen
      panelComponent: Component {
        TrayDrawerPanel {
          objectName: "trayDrawerPanel-" + (root.screen?.name || "unknown")
          screen: root.screen
        }
      }
    }

    LazyPanelSlot {
      panelName: "wallpaperPanel"
      screen: root.screen
      panelComponent: Component {
        WallpaperPanel {
          objectName: "wallpaperPanel-" + (root.screen?.name || "unknown")
          screen: root.screen
        }
      }
    }

    LazyPanelSlot {
      panelName: "networkPanel"
      screen: root.screen
      panelComponent: Component {
        NetworkPanel {
          objectName: "networkPanel-" + (root.screen?.name || "unknown")
          screen: root.screen
        }
      }
    }

    LazyPanelSlot {
      panelName: "systemStatsPanel"
      screen: root.screen
      panelComponent: Component {
        SystemStatsPanel {
          objectName: "systemStatsPanel-" + (root.screen?.name || "unknown")
          screen: root.screen
        }
      }
    }

    LazyPanelSlot {
      panelName: "usbDrivePanel"
      screen: root.screen
      panelComponent: Component {
        UsbDrivePanel {
          objectName: "usbDrivePanel-" + (root.screen?.name || "unknown")
          screen: root.screen
        }
      }
    }

    // ----------------------------------------------
    // Bar background placeholder - just for background positioning (actual bar content is in BarContentWindow)
    Item {
      id: barPlaceholder

      // Expose self as barItem for AllBackgrounds compatibility
      readonly property var barItem: barPlaceholder

      // Screen reference
      property ShellScreen screen: root.screen

      // Bar background positioning properties (per-screen)
      readonly property string barPosition: Settings.getBarPositionForScreen(screen?.name)
      readonly property bool barIsVertical: barPosition === "left" || barPosition === "right"
      readonly property bool isFramed: Settings.getEffectiveBarType() === "framed"
      readonly property real frameThickness: Settings.data.bar.frameThickness
      readonly property bool barFloating: Settings.isBarFloating()
      readonly property real barMarginH: barFloating ? Math.floor(Settings.data.bar.marginHorizontal) : 0
      readonly property real barMarginV: barFloating ? Math.floor(Settings.data.bar.marginVertical) : 0
      readonly property real barHeight: Style.getBarHeightForScreen(screen?.name)

      // Auto-hide properties (read by AllBackgrounds for background fade)
      readonly property bool autoHide: Settings.getBarDisplayModeForScreen(screen?.name) === "auto_hide"
      property bool isHidden: autoHide

      // A fullscreen window on this output covers the bar regardless of the
      // auto-hide mode — mirrors BarContentWindow.effectivelyHidden.
      readonly property bool fullscreenCovered: screen ? ((NosdCore.topic("compositor.state").data.fullscreenOutputs || []).indexOf(screen.name) !== -1) : false
      readonly property bool effectivelyHidden: isHidden || fullscreenCovered

      Connections {
        target: BarService
        function onBarAutoHideStateChanged(screenName, hidden) {
          if (screenName === barPlaceholder.screen?.name) {
            barPlaceholder.isHidden = hidden;
          }
        }
      }

      // Expose bar dimensions directly on this Item for BarBackground
      // Use screen dimensions directly.
      // Efficient mode: the background slides off the screen edge when hidden
      // (mirrors BarContentWindow's content slide)
      property real hiddenSlideX: (effectivelyHidden && Settings.data.dock.mode === "efficient") ? (barPosition === "left" ? -barHeight : (barPosition === "right" ? barHeight : 0)) : 0
      property real hiddenSlideY: (effectivelyHidden && Settings.data.dock.mode === "efficient") ? (barPosition === "top" ? -barHeight : (barPosition === "bottom" ? barHeight : 0)) : 0

      Behavior on hiddenSlideX {
        NAnim {
          duration: Style.motionPanel
          curve: "out"
        }
      }
      Behavior on hiddenSlideY {
        NAnim {
          duration: Style.motionPanel
          curve: "out"
        }
      }

      // Geometry derives from the window's own size — the bound screen
      // object may carry stale dimensions (PanelService.liveScreen) and the
      // surface always fills its output anyway.
      x: {
        var bx;
        if (barPosition === "right")
          bx = root.width - barHeight - barMarginH;
        else if (isFramed && !barIsVertical)
          bx = barMarginH + frameThickness;
        else
          bx = barMarginH;
        return bx + hiddenSlideX;
      }
      y: {
        var by;
        if (barPosition === "bottom")
          by = root.height - barHeight - barMarginV;
        else if (isFramed && barIsVertical)
          by = barMarginV + frameThickness;
        else
          by = barMarginV;
        return by + hiddenSlideY;
      }
      width: {
        if (barIsVertical) {
          return barHeight;
        }
        if (isFramed)
          return root.width - (barMarginH + frameThickness) * 2;
        return root.width - barMarginH * 2;
      }
      height: {
        if (!barIsVertical) {
          return barHeight;
        }
        if (isFramed)
          return root.height - (barMarginV + frameThickness) * 2;
        return root.height - barMarginV * 2;
      }

      // Corner states (same as Bar.qml)
      readonly property int topLeftCornerState: {
        if (barFloating)
          return 0;
        if (barPosition === "top")
          return -1;
        if (barPosition === "left")
          return -1;
        if (Settings.data.bar.outerCorners && (barPosition === "bottom" || barPosition === "right")) {
          return barIsVertical ? 1 : 2;
        }
        return -1;
      }

      readonly property int topRightCornerState: {
        if (barFloating)
          return 0;
        if (barPosition === "top")
          return -1;
        if (barPosition === "right")
          return -1;
        if (Settings.data.bar.outerCorners && (barPosition === "bottom" || barPosition === "left")) {
          return barIsVertical ? 1 : 2;
        }
        return -1;
      }

      readonly property int bottomLeftCornerState: {
        if (barFloating)
          return 0;
        if (barPosition === "bottom")
          return -1;
        if (barPosition === "left")
          return -1;
        if (Settings.data.bar.outerCorners && (barPosition === "top" || barPosition === "right")) {
          return barIsVertical ? 1 : 2;
        }
        return -1;
      }

      readonly property int bottomRightCornerState: {
        if (barFloating)
          return 0;
        if (barPosition === "bottom")
          return -1;
        if (barPosition === "right")
          return -1;
        if (Settings.data.bar.outerCorners && (barPosition === "top" || barPosition === "left")) {
          return barIsVertical ? 1 : 2;
        }
        return -1;
      }
    }

    // Screen Corners
    ScreenCorners {}

    // Blur behind the bar and open panels
    // Helper object holding computed properties for blur regions
    QtObject {
      id: backgroundBlur

      // Panel background geometry (from the currently open panel on this screen)
      readonly property var panelBg: {
        var op = PanelService.openedPanel;
        if (!op || op.screen?.name !== root.screen?.name || op.blurEnabled === false)
          return null;
        // Blur cannot fade with the closing popup — DESIGN §1.7 drops it at
        // exit start, so an arrow popup's blur rect detaches the moment
        // isClosing flips (with animationFaster === 0 every panel fades
        // instantly and gets the same treatment). Detaching now also lets
        // the removal ride the same surface commit as the content hide
        // instead of waiting for a post-finalize frame the render loop may
        // starve on (Wayland frame callbacks gate QQuickWindow.update()).
        if (op.isClosing && (op.useArrowPopup || Style.animationFaster === 0))
          return null;
        var region = op.panelRegion;
        return (region && region.visible) ? region.panelItem : null;
      }

      // Panel background geometry for the closing panel (may coexist with panelBg)
      readonly property var closingPanelBg: {
        var cp = PanelService.closingPanel;
        if (!cp || cp.screen?.name !== root.screen?.name || cp.blurEnabled === false)
          return null;
        // Same early detach as panelBg — blur does not fade (§1.7).
        if (cp.isClosing && (cp.useArrowPopup || Style.animationFaster === 0))
          return null;
        var region = cp.panelRegion;
        return (region && region.visible) ? region.panelItem : null;
      }

      // Framed bar: inner hole boundary (where the hole begins on each axis)
      // These are the x/y coordinates of the 4 inner hole corners; a floating
      // ring shifts them in by the float margins.
      readonly property real frameHoleX: barPlaceholder.barMarginH + (barPlaceholder.barPosition === "left" ? barPlaceholder.barHeight : barPlaceholder.frameThickness)
      readonly property real frameHoleY: barPlaceholder.barMarginV + (barPlaceholder.barPosition === "top" ? barPlaceholder.barHeight : barPlaceholder.frameThickness)
      readonly property real frameHoleX2: root.width - barPlaceholder.barMarginH - (barPlaceholder.barPosition === "right" ? barPlaceholder.barHeight : barPlaceholder.frameThickness)
      readonly property real frameHoleY2: root.height - barPlaceholder.barMarginV - (barPlaceholder.barPosition === "bottom" ? barPlaceholder.barHeight : barPlaceholder.frameThickness)
      readonly property real frameR: Settings.data.bar.frameRadius
    }

    // Native idle inhibitor — one per active MainScreen window.
    // Multiple inhibitors bound to the same enabled state are harmless;
    // having one per screen is more robust than picking a "primary" screen.
    IdleInhibitor {
      window: root
      enabled: NosdCore.topic("hardware.inhibit").data.inhibited === true
    }
  }

  // Centralized Keyboard Shortcuts

  // These shortcuts delegate to the opened panel's handler functions
  // Panels can implement: onEscapePressed, onTabPressed, onBackTabPressed,
  // onUpPressed, onDownPressed, onReturnPressed, etc...
  Instantiator {
    model: Settings.data.general.keybinds.keyEscape || []
    Shortcut {
      sequence: modelData
      enabled: root.isPanelOpen && (PanelService.openedPanel.onEscapePressed !== undefined) && !PanelService.isKeybindRecording
      onActivated: {
        // Esc closes the top-most modal only. The key still arrives here
        // when the popup surface has not taken keyboard focus yet.
        if (PanelService.closeScreenDialog(root.screen))
          return;
        PanelService.openedPanel.onEscapePressed();
      }
    }
  }

  Shortcut {
    sequence: "Tab"
    enabled: root.isPanelOpen && (PanelService.openedPanel.onTabPressed !== undefined)
    onActivated: PanelService.openedPanel.onTabPressed()
  }

  Shortcut {
    sequence: "Backtab"
    enabled: root.isPanelOpen && (PanelService.openedPanel.onBackTabPressed !== undefined)
    onActivated: PanelService.openedPanel.onBackTabPressed()
  }

  Instantiator {
    model: Settings.data.general.keybinds.keyUp || []
    Shortcut {
      sequence: modelData
      enabled: root.isPanelOpen && (PanelService.openedPanel.onUpPressed !== undefined) && !PanelService.isKeybindRecording
      onActivated: PanelService.openedPanel.onUpPressed()
    }
  }

  Instantiator {
    model: Settings.data.general.keybinds.keyDown || []
    Shortcut {
      sequence: modelData
      enabled: root.isPanelOpen && (PanelService.openedPanel.onDownPressed !== undefined) && !PanelService.isKeybindRecording
      onActivated: PanelService.openedPanel.onDownPressed()
    }
  }

  Instantiator {
    model: Settings.data.general.keybinds.keyEnter || []
    Shortcut {
      sequence: modelData
      enabled: root.isPanelOpen && (PanelService.openedPanel.onEnterPressed !== undefined) && !PanelService.isKeybindRecording
      onActivated: PanelService.openedPanel.onEnterPressed()
    }
  }

  Instantiator {
    model: Settings.data.general.keybinds.keyLeft || []
    Shortcut {
      sequence: modelData
      enabled: root.isPanelOpen && (PanelService.openedPanel.onLeftPressed !== undefined) && !PanelService.isKeybindRecording
      onActivated: PanelService.openedPanel.onLeftPressed()
    }
  }

  Instantiator {
    model: Settings.data.general.keybinds.keyRight || []
    Shortcut {
      sequence: modelData
      enabled: root.isPanelOpen && (PanelService.openedPanel.onRightPressed !== undefined) && !PanelService.isKeybindRecording
      onActivated: PanelService.openedPanel.onRightPressed()
    }
  }

  Shortcut {
    sequence: "Home"
    enabled: root.isPanelOpen && (PanelService.openedPanel.onHomePressed !== undefined)
    onActivated: PanelService.openedPanel.onHomePressed()
  }

  Shortcut {
    sequence: "End"
    enabled: root.isPanelOpen && (PanelService.openedPanel.onEndPressed !== undefined)
    onActivated: PanelService.openedPanel.onEndPressed()
  }

  Shortcut {
    sequence: "PgUp"
    enabled: root.isPanelOpen && (PanelService.openedPanel.onPageUpPressed !== undefined)
    onActivated: PanelService.openedPanel.onPageUpPressed()
  }

  Shortcut {
    sequence: "PgDown"
    enabled: root.isPanelOpen && (PanelService.openedPanel.onPageDownPressed !== undefined)
    onActivated: PanelService.openedPanel.onPageDownPressed()
  }
}

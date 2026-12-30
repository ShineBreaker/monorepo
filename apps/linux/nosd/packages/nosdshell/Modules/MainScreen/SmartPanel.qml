import QtQuick
import Quickshell
import qs.Commons
import qs.Services.UI
import qs.Widgets

/**
* SmartPanel for use within MainScreen
*/
Item {
  id: root

  // Screen property provided by MainScreen
  property ShellScreen screen: null

  // Panel content: Text, icons, etc...
  property Component panelContent: null

  // PanelID for binding panels to widgets of the same type
  property var panelID: null

  // Panel size properties
  property real preferredWidth: 700 // nosd:raw-ok placeholder default; every panel passes its own size
  property real preferredHeight: 900 // nosd:raw-ok placeholder default; every panel passes its own size
  // Whether opening this panel dims the desktop behind it (MainScreen shared
  // dimmer). Frame panels (control centre, settings, launcher) dim; quick
  // popups over the dock/taskbar do not — DESIGN §3.5.1 scopes the dimmer
  // to the frame, and a full-screen veil under a 300-px popup reads as
  // "the screen flashed" rather than "the panel popped".
  property bool dimsBackground: true
  property real preferredWidthRatio
  property real preferredHeightRatio
  // Default background is the maskShell semantic token (DESIGN §1.2: 常驻
  // 外壳蒙版 — the alpha is computed by the token itself, blur-off falls
  // back to 0.8). Because the token already carries the final alpha, the
  // default panel renders outside the Style.effectivePanelOpacity layer;
  // only a panel supplying an opaque color opts back into that layer with
  // ownBackgroundAlpha: false.
  property color panelBackgroundColor: Colors.maskShell
  property bool ownBackgroundAlpha: true
  property var buttonItem: null
  property bool forceAttachToBar: false

  // Anchoring properties
  property bool panelAnchorHorizontalCenter: false
  property bool panelAnchorVerticalCenter: false
  property bool panelAnchorTop: false
  property bool panelAnchorBottom: false
  property bool panelAnchorLeft: false
  property bool panelAnchorRight: false

  // Button position properties
  property bool useButtonPosition: false
  property point buttonPosition: Qt.point(0, 0)
  property int buttonWidth: 0
  property int buttonHeight: 0

  // Edge snapping: if panel is within this distance (in pixels) from a screen edge, snap
  property real edgeSnapDistance: 50

  // Panel lifecycle: closed → loading → revealing → open → closing →
  // collapsing → closed, owned by `lifecycle` below. The flag surface
  // MainScreen, PanelService and derived panels read is a projection of
  // the phase — writers go through open()/close()/finalizeClose(), which
  // transition() the machine instead of assigning booleans.
  readonly property bool isPanelOpen: !lifecycle.is("closed")

  // Keep the loaded content alive across close/open cycles (settings and
  // control-center frame): reopening skips the full tab re-instantiation
  // and shows the previous state instantly. Off by default; panels that
  // never close their content (window mode) do not need it.
  property bool keepContentAlive: false
  // Set once the content Loader finishes its first load.
  property bool _contentReady: false

  // Optional teardown hook installed by MainScreen's lazy slot: lets a heavy
  // panel drop its outer Loader after it has finished closing.
  property var _unloadHost: null

  // Reopen path for keep-alive panels: the Loader stays active so onLoaded
  // never refires; drive the same finish sequence a fresh load would run.
  onIsPanelOpenChanged: {
    if (root.isPanelOpen && root.keepContentAlive && root._contentReady && contentLoader.item)
      Qt.callLater(root.finishOpen);
  }

  // Shared tail of every open: position, reveal, fade orchestration.
  // Called from the content Loader (first open) and from the reopen hook.
  function finishOpen() {
    // The reopen hook is deferred a frame; a close that landed in between
    // must not reveal the panel again — only the loading phase may reveal
    // (a close leaves isPanelOpen up until finalize, so the flag alone
    // cannot guard this).
    if (!lifecycle.is("loading"))
      return;
    // Calculate position with stable contentPreferredWidth/Height values
    setPosition();

    // Mark dimensions as initialized to enable animations
    panelBackground.dimensionsInitialized = true;

    // Cache animation direction BEFORE isPanelVisible becomes true
    // This locks in the direction for the entire open/close cycle
    root.cachedAnimateFromTop = panelBackground.animateFromTop;
    root.cachedAnimateFromBottom = panelBackground.animateFromBottom;
    root.cachedAnimateFromLeft = panelBackground.animateFromLeft;
    root.cachedAnimateFromRight = panelBackground.animateFromRight;
    root.cachedShouldAnimateWidth = panelBackground.shouldAnimateWidth;
    root.cachedShouldAnimateHeight = panelBackground.shouldAnimateHeight;

    // Make panel visible, now only the intended dimension will animate.
    // The revealing phase carries the timers the opacityTrigger and
    // openWatchdog used to be.
    if (!lifecycle.transition("revealing"))
      return;

    if (root.animationsDisabled || root.useArrowPopup || panelBackground.slidesAlongEdge) {
      // Skip delay when animations are disabled; arrow popups and edge
      // sheets have no size animation, so the opacity fade starts at once
      lifecycle.transition("open");
    }

    opened();
  }

  // Track actual visibility (delayed until content is loaded and sized)
  readonly property bool isPanelVisible: lifecycle.is("revealing", "open", "closing", "collapsing")

  // Track size animation completion for sequential opacity animation
  readonly property bool sizeAnimationComplete: lifecycle.is("open")

  // Derived state: track opening transition
  readonly property bool isOpening: lifecycle.is("revealing")

  // Track close animation state: fade opacity first (closing), then shrink
  // size (collapsing — the old opacityFadeComplete flag).
  readonly property bool isClosing: lifecycle.is("closing", "collapsing")
  readonly property bool opacityFadeComplete: lifecycle.is("collapsing")

  // The one canonical phase. loading = content loader running, surface
  // unmapped; revealing = mapped, size growing, fade pending; open =
  // settled; closing = opacity fading out; collapsing = size shrinking.
  // The "revealing" timeouts are the old opacityTrigger (fade starts at
  // 50% of the grow) and openWatchdog (stuck reveal); the close-phase
  // timeouts are the closeWatchdog, now scoped per sub-phase.
  NStateMachine {
    id: lifecycle
    name: "panel:" + (root.objectName || "smart") + "@" + (root.screen?.name || "?")
    states: ["closed", "loading", "revealing", "open", "closing", "collapsing"]
    state: "closed"
    transitions: ({
                    "closed": ["loading"],
                    "loading": ["revealing", "closing", "closed"],
                    "revealing": ["open", "closing", "closed"],
                    "open": ["closing", "closed"],
                    "closing": ["collapsing", "open", "closed"],
                    "collapsing": ["open", "closed"]
                  })
    timeouts: ({
                 "revealing": [
                   {
                     "after": function () {
                       return Style.motionEnter * 0.5;
                     },
                     "to": "open"
                   },
                   {
                     "after": function () {
                       return (Style.motionEnter + Style.motionPopupIn) * 3;
                     },
                     "to": "open",
                     "warn": function () {
                       return "Open watchdog timeout - forcing panel visible state " + root.objectName;
                     }
                   }
                 ],
                 "closing": [
                   {
                     "after": function () {
                       return (Style.motionPopupOut + Style.motionExit) * 3;
                     },
                     "to": "closed",
                     "warn": function () {
                       return "Close watchdog timeout - forcing panel close " + root.objectName;
                     }
                   }
                 ],
                 "collapsing": [
                   {
                     "after": function () {
                       return (Style.motionPopupOut + Style.motionExit) * 3;
                     },
                     "to": "closed",
                     "warn": function () {
                       return "Close watchdog timeout - forcing panel close " + root.objectName;
                     }
                   }
                 ]
               })
    onEntered: state => {
      if (state === "closed")
        root._closedEffects();
    }
  }

  // Cached animation direction - set when panel opens, doesn't change during animation
  // These are computed once when opening and used for the entire open/close cycle
  property bool cachedAnimateFromTop: false
  property bool cachedAnimateFromBottom: false
  property bool cachedAnimateFromLeft: false
  property bool cachedAnimateFromRight: false

  readonly property bool animationsDisabled: Settings.data.general.animationDisabled
  property bool cachedShouldAnimateWidth: false
  property bool cachedShouldAnimateHeight: false

  // Whether blur should be applied behind this panel
  property bool blurEnabled: true

  // Optional per-panel shadow descriptor {blur, x, y, color} (DESIGN §1.6).
  // null keeps the general shadow settings; edge sheets set Style.shadowControlCenter.
  property var panelShadow: null

  // Close with escape key
  property bool closeWithEscape: true

  property bool exclusiveKeyboard: true

  // ------------------------------------------------------------------
  // DDE arrow popups (DESIGN §3.2): taskbar-anchored panels render as a
  // popupShell rounded rect with an arrow pointing at the taskbar item.
  // Panels that keep (or will get) their own DDE form set arrowPopup: false
  // or are matched by the denylist below.
  // ------------------------------------------------------------------
  property bool arrowPopup: true

  // ------------------------------------------------------------------
  // Edge sheets (DESIGN §3.5.1): a full-height frame flush to a screen edge
  // that slides in along that axis instead of growing. Used by the control
  // center — 408 px wide, full screen height, square corners, always on the
  // right, inset by the taskbar when that is on the right too.
  // ------------------------------------------------------------------
  property bool edgeSheet: false
  // Edge the sheet is pinned to: "right" (default, vertical sheet),
  // "left", or "bottom" (the §3.10 wallpaper filmstrip).
  property string edgeSheetEdge: "right"

  // Square corners; PanelBackground reads this for both corner states and radius
  readonly property bool squareCorners: edgeSheet

  // Same-edge inset only: the sheet sits inside the bar window's strip —
  // the efficient taskbar or the fashion status bar (§3.5.1 控制中心排在
  // 任务栏内侧). The floating dock is a capsule that overlays the sheet,
  // so it claims no inset.
  readonly property real edgeSheetInset: {
    if (!edgeSheet || edgeSheetEdge === "bottom" || !screen)
      return 0;
    return BarService.edgeBarThickness(screen.name, edgeSheetEdge);
  }

  // gxde sizes the frame to the primary rect (frame.cpp:471), which already
  // excludes the bar window's exclusive zone — so a persistent bar on the
  // top/bottom edge trims the sheet's span on that side (efficient taskbar
  // or fashion status bar alike). Auto-hidden, non-exclusive and IPC-hidden
  // bars reserve nothing; the floating dock never reserves (it overlays the
  // sheet instead).
  readonly property real edgeSheetTopCut: edgeSheetSpanCut("top")
  readonly property real edgeSheetBottomCut: edgeSheetSpanCut("bottom")

  function edgeSheetSpanCut(edge) {
    if (!edgeSheet || edgeSheetEdge === "bottom" || !screen)
      return 0;
    return BarService.edgeReservedThickness(screen.name, edge);
  }

  readonly property bool useArrowPopup: {
    if (!root.arrowPopup)
      return false;
    var n = root.objectName || "";
    var deny = ["controlCenterPanel", "settingsPanel", "sessionMenuPanel", "wallpaperPanel", "setupWizardPanel"];
    for (var i = 0; i < deny.length; ++i) {
      if (n.indexOf(deny[i] + "-") === 0)
        return false;
    }
    return true;
  }

  // Taskbar edge on this screen (per-screen override aware).
  readonly property string dockPosition: Settings.getTaskbarPositionForScreen(screen?.name || "")
  readonly property bool taskbarPresent: BarService.hasTaskbarOnScreen(screen?.name || "")
  readonly property real taskbarThickness: BarService.edgeStripThickness(screen?.name || "", dockPosition)

  // Screen-space rect of the resolved taskbar anchor (set by open())
  property rect anchorRect: Qt.rect(0, 0, 0, 0)
  property bool hasAnchorItem: false

  // Edge of the shell surface hosting the anchor item — the bar window's
  // edge for status-bar widgets, the taskbar/dock edge for dock plugins
  // (DESIGN §3.13: 挂件弹层跟随所在的表面). Falls back to the taskbar
  // edge when the host surface can't be resolved.
  readonly property string anchorEdge: hasAnchorItem ? (PanelService.surfaceEdgeOf(root.buttonItem) || dockPosition) : ""

  // Arrow edge = the side of the popup facing the anchor's shell strip;
  // "" = no arrow (popup opened without a resolvable anchor, or no taskbar).
  readonly property string arrowPopupEdge: {
    if (!useArrowPopup || !hasAnchorItem)
      return "";
    return anchorEdge;
  }
  // Arrow tip coordinate along the arrow edge (popup-box coordinates).
  // -1 hides the arrow.
  property real arrowTipPosition: -1

  // Anchored reveal slide (DESIGN §1.7 motionPopupIn/Out): the popup
  // starts popupEnterOffset toward the anchor edge and slides to rest on
  // enter; on exit it drifts popupExitOffset back toward it. Everything
  // reading panelBackground geometry — background shape, blur region and
  // content — follows the same offset (revealDX/DY in x/y below).
  property real revealDistance: (isPanelVisible && sizeAnimationComplete && !isClosing) ? 0 : (isClosing ? Style.popupExitOffset : Style.popupEnterOffset)

  Behavior on revealDistance {
    // Only the open↔close slide animates; while the panel is hidden the
    // offset must snap to the enter position so the next open starts
    // displaced — same gating as the edge-sheet x Behavior below.
    enabled: root.useArrowPopup && root.isPanelVisible && !PanelService.closedImmediately
    NAnim {
      duration: root.isClosing ? Style.motionPopupOut : Style.motionPopupIn
      curve: root.isClosing ? "cssEaseOut" : "snappy"
    }
  }

  // Slide components derived from the anchor edge ("" = fade only, e.g.
  // popups opened via IPC with no resolvable anchor).
  readonly property real revealDX: (useArrowPopup && hasAnchorItem) ? (anchorEdge === "left" ? -revealDistance : (anchorEdge === "right" ? revealDistance : 0)) : 0
  readonly property real revealDY: (useArrowPopup && hasAnchorItem) ? (anchorEdge === "top" ? -revealDistance : (anchorEdge === "bottom" ? revealDistance : 0)) : 0

  // Keyboard event handler
  // These are called from MainScreen's centralized shortcuts
  // override these in specific panels to handle shortcuts
  function onEscapePressed() {
    if (closeWithEscape)
      close();
  }

  // Expose panel region for background rendering
  readonly property var panelRegion: panelContent.geometryPlaceholder

  readonly property string barPosition: Settings.getBarPositionForScreen(screen?.name)
  readonly property bool barIsVertical: barPosition === "left" || barPosition === "right"
  readonly property real barHeight: barShouldShow ? Style.getBarHeightForScreen(screen?.name) : 0
  readonly property bool hasBar: modelData && modelData.name ? BarService.hasBarOnScreen(modelData.name) : false
  readonly property bool isFramed: Settings.getEffectiveBarType() === "framed" && hasBar
  readonly property real frameThickness: Settings.data.bar.frameThickness
  readonly property bool barFloating: Settings.isBarFloating()
  readonly property real barMarginH: (barFloating && barShouldShow) ? Math.ceil(Settings.data.bar.marginHorizontal) : 0
  readonly property real barMarginV: (barFloating && barShouldShow) ? Math.ceil(Settings.data.bar.marginVertical) : 0
  readonly property real attachmentOverlap: 1 // Panel extends into bar area to fix hairline gap with fractional scaling

  // Per-edge shell-strip clearance, always read via BarService's edge
  // functions (CODING_STANDARDS "QML 规则" bar-clearance 条) — never
  // hand-assembled from barHeight + float margin + frameThickness here.
  // edgeClearance already encodes the branches: the bar window plus its
  // float margin on the bar's own edge, the framed ring band (plus float
  // margin) on the others. Gated on barShouldShow like barHeight above so a
  // hidden bar reserves nothing.
  readonly property real edgeClearanceLeft: barShouldShow ? BarService.edgeClearance(screen?.name || "", "left") : 0
  readonly property real edgeClearanceRight: barShouldShow ? BarService.edgeClearance(screen?.name || "", "right") : 0
  readonly property real edgeClearanceTop: barShouldShow ? BarService.edgeClearance(screen?.name || "", "top") : 0
  readonly property real edgeClearanceBottom: barShouldShow ? BarService.edgeClearance(screen?.name || "", "bottom") : 0

  // Check if bar should be visible on this screen
  readonly property bool barShouldShow: {
    if (!BarService.effectivelyVisible)
      return false;
    return BarService.hasBarOnScreen(screen?.name || "");
  }

  // Helper to detect if any anchor is explicitly set
  readonly property bool hasExplicitHorizontalAnchor: panelAnchorHorizontalCenter || panelAnchorLeft || panelAnchorRight
  readonly property bool hasExplicitVerticalAnchor: panelAnchorVerticalCenter || panelAnchorTop || panelAnchorBottom

  // Effective anchor properties (depend on allowAttach)
  // These are true when allowAttach is enabled AND:
  // 1. Explicitly anchored to that edge, OR
  // 2. Using button position and bar is on that edge, OR
  // 3. No explicit anchors and bar is on that edge (default centering behavior)
  readonly property bool effectivePanelAnchorTop: panelContent.allowAttach && (panelAnchorTop || (useButtonPosition && barPosition === "top") || (!hasExplicitVerticalAnchor && barPosition === "top" && !barIsVertical))
  readonly property bool effectivePanelAnchorBottom: panelContent.allowAttach && (panelAnchorBottom || (useButtonPosition && barPosition === "bottom") || (!hasExplicitVerticalAnchor && barPosition === "bottom" && !barIsVertical))
  readonly property bool effectivePanelAnchorLeft: panelContent.allowAttach && (panelAnchorLeft || (useButtonPosition && barPosition === "left") || (!hasExplicitHorizontalAnchor && barPosition === "left" && barIsVertical))
  readonly property bool effectivePanelAnchorRight: panelContent.allowAttach && (panelAnchorRight || (useButtonPosition && barPosition === "right") || (!hasExplicitHorizontalAnchor && barPosition === "right" && barIsVertical))

  signal opened
  signal closed

  Connections {
    target: Style

    function onUiScaleRatioChanged() {
      if (root.isPanelOpen && root.isPanelVisible) {
        root.setPosition();
      }
    }
  }

  // Panel visibility and sizing
  visible: isPanelVisible
  width: parent ? parent.width : 0
  height: parent ? parent.height : 0

  // Panel control functions
  function toggle(buttonItem, buttonName) {
    if (!isPanelOpen || isClosing) {
      open(buttonItem, buttonName);
    } else {
      close();
    }
  }

  function open(buttonItem, buttonName) {
    // A close animation is still running: isPanelOpen only clears at
    // finalizeClose, so without cancelling here the open request would be
    // silently eaten and the panel would finish closing anyway. Flip the
    // close flags back — the opacity/size bindings return to their open
    // targets and the panel animates back open from wherever it was.
    if (root.isClosing) {
      // Cancel the in-flight close: bindings return to their open targets
      // and the panel animates back open from wherever it was. A stale
      // finalizeClose queued via Qt.callLater is rejected by its phase
      // check — that job used to be the closeFinalized sentinel flag.
      lifecycle.transition("open");
    }

    // Reset immediate close flag to ensure animations work properly
    PanelService.closedImmediately = false;
    // Reset to default - fixes panel being stuck in one position
    root.useButtonPosition = false;
    root.anchorRect = Qt.rect(0, 0, 0, 0);
    root.hasAnchorItem = false;
    root.arrowTipPosition = -1;

    if (!buttonItem && buttonName) {
      // Check if buttonName is actually a point object (click coordinates)
      if (typeof buttonName === "object" && buttonName.x !== undefined && buttonName.y !== undefined) {
        root.buttonItem = null;
        // Click coordinates arrive in the caller window's local space.
        // Bar-window callers dominate this path; convert via the bar
        // window's own screen origin (BarContentWindow.screenOrigin math).
        var barWindowX = 0;
        var barWindowY = 0;
        var screenWidth = root.screen?.width || 0;
        var screenHeight = root.screen?.height || 0;

        if (root.barPosition === "right") {
          barWindowX = screenWidth - root.barMarginH - root.barHeight;
        } else if (root.barPosition === "left") {
          barWindowX = root.barMarginH;
        } else if (root.isFramed) {
          barWindowX = root.barMarginH + root.frameThickness;
        } else {
          // Horizontal floating bars: BarContentWindow has margins.left = barMarginH
          barWindowX = root.barMarginH;
        }

        if (root.barPosition === "bottom") {
          barWindowY = screenHeight - root.barMarginV - root.barHeight;
        } else if (root.barPosition === "top") {
          barWindowY = root.barMarginV;
        } else if (root.isFramed) {
          barWindowY = root.barMarginV + root.frameThickness;
        } else {
          // Vertical floating bars: BarContentWindow has margins.top = barMarginV
          barWindowY = root.barMarginV;
        }

        root.buttonPosition = Qt.point(barWindowX + buttonName.x, barWindowY + buttonName.y);
        root.buttonWidth = 0;
        root.buttonHeight = 0;
        root.useButtonPosition = true;
      } else {
        // buttonName is a widget name, look it up (finds both bar and
        // fashion-dock plugin instances)
        buttonItem = BarService.lookupWidget(buttonName, screen.name);
      }
    }

    // Resolve the anchor item to a screen-space rect. Works for items in
    // both taskbar windows (efficient bar, fashion dock) via their
    // screenOrigin; PanelService.screenRectOf does the mapping.
    if (buttonItem && typeof buttonItem.mapToItem === "function") {
      var rect = PanelService.screenRectOf(buttonItem, root.screen);
      if (rect) {
        root.buttonItem = buttonItem;
        root.buttonPosition = Qt.point(rect.x, rect.y);
        root.buttonWidth = rect.width;
        root.buttonHeight = rect.height;
        root.useButtonPosition = true;
        root.anchorRect = rect;
        root.hasAnchorItem = true;
      } else {
        Logger.w("SmartPanel", "Failed to get button position, using default positioning");
        root.buttonItem = null;
        root.useButtonPosition = false;
      }
    } else if (!root.useButtonPosition) {
      // No valid button provided and no click position: reset button position mode
      root.buttonItem = null;
    }

    // Enter loading: the flag projection activates content loading, but
    // the surface stays unmapped until finishOpen() reveals it.
    beginOpen();

    // Notify PanelService
    PanelService.willOpenPanel(root);

    // Position and visibility will be set by Loader.onLoaded
    // This ensures no flicker from default size to content size
  }

  // Entry point for the closed → loading edge — also called by derived
  // panels that replicate open() (SettingsPanel's window-mode dispatcher);
  // the phase flags themselves stay read-only projections.
  function beginOpen() {
    if (lifecycle.is("closed"))
      lifecycle.transition("loading");
  }

  function close() {
    if (lifecycle.is("closed"))
      return;

    // Reset immediate close flag to ensure animations work properly
    PanelService.closedImmediately = false;

    // Start close sequence: fade opacity first. Entering "closing" leaves
    // "revealing"/"loading", which disarms their timeouts — the explicit
    // opacityTrigger/openWatchdog .stop() calls the flags needed are gone.
    lifecycle.transition("closing");

    // If opacity is already 0 (closed during open animation before fade-in),
    // skip directly to the shrink phase.
    if (root.opacity === 0.0)
      lifecycle.transition("collapsing");

    // Opacity will fade out, then size will shrink, then finalizeClose() will complete
    Logger.d("SmartPanel", "Closing panel", objectName);
  }

  function closeImmediately() {
    // Close without any animation, useful for app launches to avoid focus
    // issues. Signal immediate close BEFORE the transition so every binding
    // the phase flip re-evaluates (dimmer, Behaviors) sees it down. The
    // "closed" entry effects then run closedPanel()/closed()/flush() —
    // force keeps a closed→closed self-edge a real close for panels that
    // were never really opened.
    PanelService.closedImmediately = true;
    lifecycle.transition("closed", true);

    Logger.d("SmartPanel", "Panel closed immediately", objectName);
  }

  // Runs once on every entry into "closed" — the normal finalize, a
  // watchdog force-close and closeImmediately() all converge here.
  function _closedEffects() {
    // Keep-alive panels hold their content: the Loader stays active and
    // the measured dimensions stay valid, so reopening skips the reload.
    if (!root.keepContentAlive)
      panelBackground.dimensionsInitialized = false;

    PanelService.closedPanel(root);
    closed();

    // Flush pending double-buffered Wayland state (blur regions) that won't
    // be committed otherwise — after an app launch the compositor may stop
    // sending frame callbacks, leaving the render loop idle.
    flushSurfaceState();
  }

  function finalizeClose() {
    // Only a live close may finalize: a finalize queued via Qt.callLater
    // is stale once the phase has moved on (a revive, an immediate close).
    if (!lifecycle.is("closing", "collapsing")) {
      Logger.w("SmartPanel", "finalizeClose called outside a close - ignoring", objectName);
      return;
    }

    lifecycle.transition("closed");

    Logger.d("SmartPanel", "Panel close finalized", objectName);
  }

  // Opacity fade-out finished: advance to the shrink phase, or finalize at
  // once when no size animation exists to wait for (centered attached and
  // arrow panels shrink nothing; detached panels still shrink for real).
  function _fadeOutDone() {
    lifecycle.transition("collapsing");
    var shouldFinalizeNow = panelContent.geometryPlaceholder && !panelContent.geometryPlaceholder.shouldAnimateWidth && !panelContent.geometryPlaceholder.shouldAnimateHeight;
    if (shouldFinalizeNow)
      Qt.callLater(root.finalizeClose);
  }

  // Push pending double-buffered Wayland state (blur/mask regions) to the
  // compositor without waiting for a rendered frame — an instant close can
  // render zero frames, leaving the last committed region ghosted.
  // flushWaylandState is a nosDshell fork extension (calling a missing method
  // throws a TypeError even through ?.); on stock quickshell
  // QQuickWindow.update() schedules the frame whose present carries the
  // same pending state. Same dispatch as NSurfaceRegion.scheduleRegionFlush.
  function flushSurfaceState() {
    const win = Window.window;
    if (!win)
      return;
    if (win.flushWaylandState)
      win.flushWaylandState();
    else if (win.update)
      win.update();
  }

  function setPosition() {
    // Don't calculate position if parent dimensions aren't available yet
    // This prevents centering around (0,0) when width/height are still 0
    if (!root.width || !root.height) {
      Logger.d("SmartPanel", "Skipping setPosition - dimensions not ready:", root.width, "x", root.height);
      // Retry on next frame when dimensions should be available
      Qt.callLater(setPosition);
      return;
    }

    // Effective screen margins (account for frame band + float margin)
    var effMarginL = Style.marginL + (root.isFramed ? root.frameThickness + root.barMarginH : 0);
    var effMarginR = Style.marginL + (root.isFramed ? root.frameThickness + root.barMarginH : 0);
    var effMarginT = Style.marginL + (root.isFramed ? root.frameThickness + root.barMarginV : 0);
    var effMarginB = Style.marginL + (root.isFramed ? root.frameThickness + root.barMarginV : 0);

    // Calculate panel dimensions first (needed for positioning)
    var w;
    // Priority 1: Content-driven size (dynamic)
    if (contentLoader.item && contentLoader.item.contentPreferredWidth !== undefined) {
      w = contentLoader.item.contentPreferredWidth;
    } // Priority 2: Ratio-based size
    else if (root.preferredWidthRatio !== undefined) {
      w = Math.round(Math.max(root.width * root.preferredWidthRatio, root.preferredWidth));
    } // Priority 3: Static preferred width
    else {
      w = root.preferredWidth;
    }
    var panelWidth = Math.min(w, root.width - effMarginL - effMarginR);
    // For floating bars, additionally clamp to available space accounting for corner insets
    if (root.barFloating && !root.barIsVertical) {
      var floatCornerInset = Style.radiusWindow * 2;
      panelWidth = Math.min(panelWidth, root.width - 2 * (root.barMarginH + floatCornerInset));
    }

    var h;
    // Priority 1: Content-driven size (dynamic)
    if (contentLoader.item && contentLoader.item.contentPreferredHeight !== undefined) {
      h = contentLoader.item.contentPreferredHeight;
    } // Priority 2: Ratio-based size
    else if (root.preferredHeightRatio !== undefined) {
      h = Math.round(Math.max(root.height * root.preferredHeightRatio, root.preferredHeight));
    } // Priority 3: Static preferred height
    else {
      h = root.preferredHeight;
    }
    // Height clamp reserves only what the top/bottom strips actually occupy
    // (bar window + float margin on the bar's edge, framed ring band on the
    // others), via the per-edge clearances above — the old form subtracted
    // the bar's thickness whichever edge it sat on, over-trimming panels
    // beside vertical bars.
    var panelHeight = Math.min(h, root.height - root.edgeClearanceTop - root.edgeClearanceBottom - 2 * Style.marginL);
    // For vertical floating bars, clamp panelHeight to available space accounting for corner insets
    if (root.barFloating && root.barIsVertical) {
      var floatCornerInset = Style.radiusWindow * 2;
      panelHeight = Math.min(panelHeight, root.height - 2 * (root.barMarginV + floatCornerInset));
    }

    // Update panelBackground target size (will be animated)
    panelBackground.targetWidth = panelWidth;
    panelBackground.targetHeight = panelHeight;

    // ===== Edge sheet placement (DESIGN §3.5.1) =====
    // Full-height frame flush to the screen edge, inset by the taskbar when
    // that is on the same side. No grow/shrink animation: it slides along the
    // edge axis instead (see panelBackground.x).
    if (root.edgeSheet) {
      // Bottom edge sheet (DESIGN §3.10 wallpaper filmstrip): full screen
      // width, flush to the bottom edge. Content is responsible for clearing
      // the taskbar itself, so this branch only pins the sheet to the edge.
      if (root.edgeSheetEdge === "bottom") {
        panelBackground.slidesAlongEdge = false;
        panelBackground.targetWidth = root.width;
        panelBackground.targetHeight = Math.min(h, root.height);
        panelBackground.targetX = 0;
        panelBackground.targetY = root.height - panelBackground.targetHeight;
        return;
      }
      panelBackground.slidesAlongEdge = true;
      // Edge sheets span the work area: full screen height minus the strip an
      // exclusive efficient bar claims on the top/bottom edge.
      panelBackground.targetWidth = panelWidth;
      panelBackground.targetHeight = Math.min(h, root.height - root.edgeSheetTopCut - root.edgeSheetBottomCut);
      panelBackground.targetX = Math.round(root.edgeSheetEdge === "right" ? root.width - root.edgeSheetInset - panelWidth : root.edgeSheetInset);
      panelBackground.targetY = root.edgeSheetTopCut;
      return;
    }

    panelBackground.slidesAlongEdge = false;

    // ===== Arrow popup placement (DESIGN §3.2 DockPopupWindow) =====
    // Body sits on the inner side of the taskbar; the arrow tip is
    // Style.popupGap from the anchor item's inner edge and the body is
    // offset by Style.popupArrowHeight. Centered on the anchor along the
    // taskbar axis, clamped to the screen with a 10 px margin (the arrow
    // follows the anchor; ArrowRect clamps it off the corners).
    if (root.useArrowPopup) {
      var arrowH = Style.popupArrowHeight;
      var popupMargin = 10;
      var bodyX;
      var bodyY;

      if (root.hasAnchorItem) {
        var ax = root.anchorRect.x;
        var ay = root.anchorRect.y;
        var aw = root.anchorRect.width;
        var ahh = root.anchorRect.height;
        switch (root.anchorEdge) {
        case "top":
          bodyY = ay + ahh + Style.popupGap + arrowH;
          bodyX = ax + aw / 2 - panelWidth / 2;
          break;
        case "bottom":
          bodyY = ay - Style.popupGap - arrowH - panelHeight;
          bodyX = ax + aw / 2 - panelWidth / 2;
          break;
        case "left":
          bodyX = ax + aw + Style.popupGap + arrowH;
          bodyY = ay + ahh / 2 - panelHeight / 2;
          break;
        default:
          // "right"
          bodyX = ax - Style.popupGap - arrowH - panelWidth;
          bodyY = ay + ahh / 2 - panelHeight / 2;
          break;
        }
      } else {
        // No resolvable anchor (IPC/keybind, or plugin not on the taskbar):
        // center along the taskbar axis on its inner side, no arrow. The
        // body keeps the same distance from the taskbar as anchored popups.
        // The strip the popup hangs from: the taskbar edge when present,
        // else the bar window's edge (a screen with only the fashion status
        // bar still anchors shell popups).
        var stripEdge = root.taskbarPresent ? root.dockPosition : Settings.getBarPositionForScreen(screen?.name || "");
        var strip = BarService.edgeClearance(screen?.name || "", stripEdge);
        if (strip <= 0) {
          bodyX = (root.width - panelWidth) / 2;
          bodyY = (root.height - panelHeight) / 2;
        } else {
          switch (stripEdge) {
          case "top":
            bodyX = (root.width - panelWidth) / 2;
            bodyY = strip + Style.popupGap + arrowH;
            break;
          case "bottom":
            bodyX = (root.width - panelWidth) / 2;
            bodyY = root.height - strip - Style.popupGap - arrowH - panelHeight;
            break;
          case "left":
            bodyX = strip + Style.popupGap + arrowH;
            bodyY = (root.height - panelHeight) / 2;
            break;
          default:
            // "right"
            bodyX = root.width - strip - Style.popupGap - arrowH - panelWidth;
            bodyY = (root.height - panelHeight) / 2;
            break;
          }
        }
      }

      // Clamp to the screen with a 10 px margin
      bodyX = Math.max(popupMargin, Math.min(bodyX, root.width - panelWidth - popupMargin));
      bodyY = Math.max(popupMargin, Math.min(bodyY, root.height - panelHeight - popupMargin));

      // Arrow tip follows the anchor center along the arrow edge
      if (root.hasAnchorItem) {
        if (root.anchorEdge === "top" || root.anchorEdge === "bottom") {
          root.arrowTipPosition = ax + aw / 2 - bodyX;
        } else {
          root.arrowTipPosition = ay + ahh / 2 - bodyY;
        }
      } else {
        root.arrowTipPosition = -1;
      }

      panelBackground.targetX = Math.round(bodyX);
      panelBackground.targetY = Math.round(bodyY);
      return;
    }

    // Pre-compute bar edge positions with overlap (used multiple times below)
    // For attached panels, we extend slightly into the bar area to prevent hairline gaps.
    // The inner edge line is the per-edge clearance (bar window + float
    // margin on the bar's edge, framed ring band otherwise), attachmentOverlap
    // rides on top of it as this component's own anti-hairline overlap.
    var leftBarEdgeWithOverlap = root.edgeClearanceLeft - root.attachmentOverlap;
    var rightBarEdgeWithOverlap = root.width - root.edgeClearanceRight + root.attachmentOverlap;
    var topBarEdgeWithOverlap = root.edgeClearanceTop - root.attachmentOverlap;
    var bottomBarEdgeWithOverlap = root.height - root.edgeClearanceBottom + root.attachmentOverlap;

    // Calculate position
    var calculatedX;
    var calculatedY;

    // ===== X POSITIONING =====
    if (root.useButtonPosition && root.width > 0 && panelWidth > 0) {
      if (root.barIsVertical) {
        // For vertical bars
        if (panelContent.allowAttach) {
          // Attached panels: align with bar edge (left or right side)
          if (root.barPosition === "left") {
            calculatedX = leftBarEdgeWithOverlap;
          } else {
            calculatedX = rightBarEdgeWithOverlap - panelWidth;
          }
        } else {
          // Detached panels: center on button X position
          var panelX = root.buttonPosition.x + root.buttonWidth / 2 - panelWidth / 2;
          var minX = effMarginL;
          var maxX = root.width - panelWidth - effMarginR;

          // Account for vertical bar taking up space
          if (root.barPosition === "left") {
            minX = root.edgeClearanceLeft + Style.marginL;
          } else if (root.barPosition === "right") {
            maxX = root.width - root.edgeClearanceRight - panelWidth - Style.marginL;
          }

          panelX = Math.max(minX, Math.min(panelX, maxX));
          calculatedX = panelX;
        }
      } else {
        // For horizontal bars, center panel on button X position
        var panelX = root.buttonPosition.x + root.buttonWidth / 2 - panelWidth / 2;
        if (panelContent.allowAttach) {
          var cornerInset = root.barFloating ? Style.radiusWindow * 2 : 0;
          var barLeftEdge = (root.isFramed ? root.frameThickness - root.attachmentOverlap : 0) + root.barMarginH + cornerInset;
          var barRightEdge = root.width - (root.isFramed ? root.frameThickness - root.attachmentOverlap : 0) - root.barMarginH - cornerInset;
          panelX = Math.max(barLeftEdge, Math.min(panelX, barRightEdge - panelWidth));
        } else {
          panelX = Math.max(effMarginL, Math.min(panelX, root.width - panelWidth - effMarginR));
        }
        calculatedX = panelX;
      }
    } else {
      // Standard anchor positioning
      if (root.panelAnchorHorizontalCenter) {
        if (root.barIsVertical) {
          if (root.barPosition === "left") {
            var availableStart = root.edgeClearanceLeft;
            var availableWidth = root.width - availableStart - root.edgeClearanceRight;
            calculatedX = availableStart + (availableWidth - panelWidth) / 2;
          } else if (root.barPosition === "right") {
            var availableWidth = root.width - root.edgeClearanceLeft - root.edgeClearanceRight;
            calculatedX = root.edgeClearanceLeft + (availableWidth - panelWidth) / 2;
          } else {
            calculatedX = (root.width - panelWidth) / 2;
          }
        } else {
          calculatedX = (root.width - panelWidth) / 2;
        }
      } else if (root.panelAnchorRight) {
        // Use raw panelAnchorRight for positioning decision
        if (root.effectivePanelAnchorRight) {
          // Attached: snap to edge/bar
          if (root.barIsVertical && root.barPosition === "right") {
            calculatedX = rightBarEdgeWithOverlap - panelWidth;
          } else {
            var panelOnSameEdgeAsBar = (root.barPosition === "top" && root.effectivePanelAnchorTop) || (root.barPosition === "bottom" && root.effectivePanelAnchorBottom);
            if (!root.barIsVertical && root.barFloating && panelOnSameEdgeAsBar) {
              var rightCornerInset = Style.radiusWindow * 2;
              calculatedX = root.width - root.barMarginH - rightCornerInset - panelWidth;
            } else {
              calculatedX = root.width - panelWidth - (root.isFramed ? root.frameThickness - root.attachmentOverlap + root.barMarginH : 0);
            }
          }
        } else {
          // Not attached: position at right with margin
          calculatedX = root.width - panelWidth - effMarginR;
        }
      } else if (root.panelAnchorLeft) {
        // Use raw panelAnchorLeft for positioning decision
        if (root.effectivePanelAnchorLeft) {
          // Attached: snap to edge/bar
          if (root.barIsVertical && root.barPosition === "left") {
            calculatedX = leftBarEdgeWithOverlap;
          } else {
            var panelOnSameEdgeAsBar = (root.barPosition === "top" && root.effectivePanelAnchorTop) || (root.barPosition === "bottom" && root.effectivePanelAnchorBottom);
            if (!root.barIsVertical && root.barFloating && panelOnSameEdgeAsBar) {
              var leftCornerInset = Style.radiusWindow * 2;
              calculatedX = root.barMarginH + leftCornerInset;
            } else {
              calculatedX = (root.isFramed ? root.frameThickness - root.attachmentOverlap + root.barMarginH : 0);
            }
          }
        } else {
          // Not attached: position at left with margin
          calculatedX = effMarginL;
        }
      } else {
        // No explicit anchor: attach to bar if allowAttach, otherwise center
        if (root.barIsVertical) {
          if (panelContent.allowAttach) {
            // Attach to the bar edge (with overlap into bar area)
            if (root.barPosition === "left") {
              calculatedX = leftBarEdgeWithOverlap;
            } else {
              calculatedX = rightBarEdgeWithOverlap - panelWidth;
            }
          } else {
            // Not attached: center in available space
            if (root.barPosition === "left") {
              var availableStart = root.edgeClearanceLeft;
              var availableWidth = root.width - availableStart - root.edgeClearanceRight - Style.marginL;
              calculatedX = availableStart + (availableWidth - panelWidth) / 2;
            } else {
              var availableWidth = root.width - root.edgeClearanceLeft - root.edgeClearanceRight - Style.marginL;
              calculatedX = root.edgeClearanceLeft + Style.marginL + (availableWidth - panelWidth) / 2;
            }
          }
        } else {
          if (panelContent.allowAttach) {
            var cornerInset = Style.radiusWindow + (root.barFloating ? Style.radiusWindow : 0);
            var barLeftEdge = (root.isFramed ? root.frameThickness - root.attachmentOverlap : 0) + root.barMarginH + cornerInset;
            var barRightEdge = root.width - (root.isFramed ? root.frameThickness - root.attachmentOverlap : 0) - root.barMarginH - cornerInset;
            var centeredX = (root.width - panelWidth) / 2;
            calculatedX = Math.max(barLeftEdge, Math.min(centeredX, barRightEdge - panelWidth));
          } else {
            calculatedX = (root.width - panelWidth) / 2;
          }
        }
      }
    }

    // Edge snapping for X
    if (panelContent.allowAttach && !root.barFloating && root.width > 0 && panelWidth > 0) {
      var leftEdgePos = root.barPosition === "left" ? leftBarEdgeWithOverlap : (root.isFramed ? root.frameThickness - root.attachmentOverlap : 0) + root.barMarginH;
      var rightEdgePos = root.barPosition === "right" ? rightBarEdgeWithOverlap - panelWidth : root.width - (root.isFramed ? root.frameThickness - root.attachmentOverlap : 0) - root.barMarginH - panelWidth;

      // Only snap to left edge if panel is actually meant to be at left (or no explicit anchor)
      var shouldSnapToLeft = root.effectivePanelAnchorLeft || (!root.hasExplicitHorizontalAnchor && root.barPosition === "left");
      // Only snap to right edge if panel is actually meant to be at right (or no explicit anchor)
      var shouldSnapToRight = root.effectivePanelAnchorRight || (!root.hasExplicitHorizontalAnchor && root.barPosition === "right");

      if (shouldSnapToLeft && Math.abs(calculatedX - leftEdgePos) <= root.edgeSnapDistance) {
        calculatedX = leftEdgePos;
      } else if (shouldSnapToRight && Math.abs(calculatedX - rightEdgePos) <= root.edgeSnapDistance) {
        calculatedX = rightEdgePos;
      }
    }

    // ===== Y POSITIONING =====
    if (root.useButtonPosition && root.height > 0 && panelHeight > 0) {
      if (root.barPosition === "top") {
        if (panelContent.allowAttach) {
          calculatedY = topBarEdgeWithOverlap;
        } else {
          calculatedY = root.edgeClearanceTop + Style.marginM;
        }
      } else if (root.barPosition === "bottom") {
        if (panelContent.allowAttach) {
          calculatedY = bottomBarEdgeWithOverlap - panelHeight;
        } else {
          calculatedY = root.height - root.edgeClearanceBottom - panelHeight - Style.marginM;
        }
      } else if (root.barIsVertical) {
        var panelY = root.buttonPosition.y + root.buttonHeight / 2 - panelHeight / 2;
        var extraPadding = (panelContent.allowAttach && root.barFloating) ? Style.radiusWindow : 0;
        if (panelContent.allowAttach) {
          var cornerInset = extraPadding + (root.barFloating ? Style.radiusWindow : 0);
          var barTopEdge = (root.isFramed ? root.frameThickness - root.attachmentOverlap : 0) + root.barMarginV + cornerInset;
          var barBottomEdge = root.height - (root.isFramed ? root.frameThickness - root.attachmentOverlap : 0) - root.barMarginV - cornerInset;
          panelY = Math.max(barTopEdge, Math.min(panelY, barBottomEdge - panelHeight));
        } else {
          panelY = Math.max(effMarginT + extraPadding, Math.min(panelY, root.height - panelHeight - effMarginB - extraPadding));
        }
        calculatedY = panelY;
      }
    } else {
      // Standard anchor positioning
      // Clearance of whichever horizontal edge the bar sits on (top or
      // bottom) plus the breathing margin — same recipe as the detached
      // button-anchored branches above.
      var barOffset = !panelContent.allowAttach && (root.barPosition === "top" || root.barPosition === "bottom") ? (root.barPosition === "top" ? root.edgeClearanceTop : root.edgeClearanceBottom) + Style.marginM : 0;

      if (panelContent.allowAttach && !root.barIsVertical) {
        // Attached to horizontal bar: position with overlap
        if ((root.effectivePanelAnchorTop && root.barPosition === "top") || (!root.hasExplicitVerticalAnchor && root.barPosition === "top")) {
          calculatedY = topBarEdgeWithOverlap;
        } else if ((root.effectivePanelAnchorBottom && root.barPosition === "bottom") || (!root.hasExplicitVerticalAnchor && root.barPosition === "bottom")) {
          calculatedY = bottomBarEdgeWithOverlap - panelHeight;
        }
      }

      if (calculatedY === undefined) {
        if (root.panelAnchorVerticalCenter) {
          if (!root.barIsVertical) {
            if (root.barPosition === "top") {
              var availableStart = root.edgeClearanceTop;
              var availableHeight = root.height - availableStart - root.edgeClearanceBottom;
              calculatedY = availableStart + (availableHeight - panelHeight) / 2;
            } else if (root.barPosition === "bottom") {
              var availableHeight = root.height - root.edgeClearanceTop - root.edgeClearanceBottom;
              calculatedY = root.edgeClearanceTop + (availableHeight - panelHeight) / 2;
            } else {
              calculatedY = (root.height - panelHeight) / 2;
            }
          } else {
            calculatedY = (root.height - panelHeight) / 2;
          }
        } else if (root.panelAnchorTop) {
          if (root.effectivePanelAnchorTop) {
            calculatedY = root.barPosition === "top" ? topBarEdgeWithOverlap : (root.isFramed ? root.frameThickness - root.attachmentOverlap + root.barMarginV : 0);
          } else {
            var topBarOffset = (root.barPosition === "top") ? barOffset : 0;
            calculatedY = topBarOffset + effMarginT;
          }
        } else if (root.panelAnchorBottom) {
          if (root.effectivePanelAnchorBottom) {
            calculatedY = root.barPosition === "bottom" ? bottomBarEdgeWithOverlap - panelHeight : root.height - panelHeight - (root.isFramed ? root.frameThickness - root.attachmentOverlap + root.barMarginV : 0);
          } else {
            var bottomBarOffset = (root.barPosition === "bottom") ? barOffset : 0;
            calculatedY = root.height - panelHeight - bottomBarOffset - effMarginB;
          }
        } else {
          // No explicit vertical anchor
          if (root.barIsVertical) {
            if (panelContent.allowAttach) {
              var cornerInset = root.barFloating ? Style.radiusWindow * 2 : 0;
              var barTopEdge = (root.isFramed ? root.frameThickness - root.attachmentOverlap : 0) + root.barMarginV + cornerInset;
              var barBottomEdge = root.height - (root.isFramed ? root.frameThickness - root.attachmentOverlap : 0) - root.barMarginV - cornerInset;
              var centeredY = (root.height - panelHeight) / 2;
              calculatedY = Math.max(barTopEdge, Math.min(centeredY, barBottomEdge - panelHeight));
            } else {
              calculatedY = (root.height - panelHeight) / 2;
            }
          } else {
            // Horizontal bar, not attached
            if (root.barPosition === "top") {
              calculatedY = barOffset + effMarginT;
            } else if (root.barPosition === "bottom") {
              calculatedY = effMarginT;
            } else {
              calculatedY = effMarginT;
            }
          }
        }
      }
    }

    // Edge snapping for Y
    if (panelContent.allowAttach && !root.barFloating && root.height > 0 && panelHeight > 0) {
      var topEdgePos = root.barPosition === "top" ? topBarEdgeWithOverlap : (root.isFramed ? root.frameThickness - root.attachmentOverlap : 0) + root.barMarginV;
      var bottomEdgePos = root.barPosition === "bottom" ? bottomBarEdgeWithOverlap - panelHeight : root.height - (root.isFramed ? root.frameThickness - root.attachmentOverlap : 0) - root.barMarginV - panelHeight;

      // Only snap to top edge if panel is actually meant to be at top (or no explicit anchor)
      var shouldSnapToTop = root.effectivePanelAnchorTop || (!root.hasExplicitVerticalAnchor && root.barPosition === "top");
      // Only snap to bottom edge if panel is actually meant to be at bottom (or no explicit anchor)
      var shouldSnapToBottom = root.effectivePanelAnchorBottom || (!root.hasExplicitVerticalAnchor && root.barPosition === "bottom");

      if (shouldSnapToTop && Math.abs(calculatedY - topEdgePos) <= root.edgeSnapDistance) {
        calculatedY = topEdgePos;
      } else if (shouldSnapToBottom && Math.abs(calculatedY - bottomEdgePos) <= root.edgeSnapDistance) {
        calculatedY = bottomEdgePos;
      }
    }

    // Apply calculated positions (set targets for animation)
    panelBackground.targetX = calculatedX;
    panelBackground.targetY = calculatedY;

    // Logger.d("SmartPanel", "Position calculated:", calculatedX, calculatedY);
    // Logger.d("SmartPanel", "  Panel size:", panelWidth, "x", panelHeight);
    // Logger.d("SmartPanel", "  Parent size:", root.width, "x", root.height);
  }

  // Watch for changes in content-driven sizes and update position
  Connections {
    target: contentLoader.item
    ignoreUnknownSignals: true

    function onContentPreferredWidthChanged() {
      if (root.isPanelOpen && root.isPanelVisible) {
        root.setPosition();
      }
    }

    function onContentPreferredHeightChanged() {
      if (root.isPanelOpen && root.isPanelVisible) {
        root.setPosition();
      }
    }
  }

  // Opacity animation
  // Opening: fade in after size animation reaches 75%
  // Closing: fade out immediately
  opacity: {
    if (isClosing)
      return 0.0; // Fade out when closing
    if (isPanelVisible && sizeAnimationComplete)
      return 1.0; // Fade in when opening
    return 0.0;
  }

  Behavior on opacity {
    enabled: !PanelService.closedImmediately
    NAnim {
      id: opacityAnimation
      // DESIGN §1.7: arrow popups fade with the popover recipe
      // (motionPopupIn/Out); other panels fade in like a dialog once their
      // size has grown halfway and fade out fast before they shrink.
      duration: root.isClosing ? Style.motionPopupOut : (root.useArrowPopup ? Style.motionPopupIn : Style.motionDialogIn)
      curve: root.isClosing ? "cssEaseOut" : (root.useArrowPopup ? "snappy" : "out")

      onRunningChanged: {
        // Safety: If animation didn't run (zero duration), handle immediately —
        // the fade→shrink edge must be taken here or the close stalls, since
        // no running-change will ever fire afterwards.
        if (!running && duration === 0) {
          if (root.isClosing && root.opacity === 0.0)
            root._fadeOutDone();
          return;
        }

        // When opacity fade completes during close, move to the shrink phase.
        if (!running && root.isClosing && root.opacity === 0.0)
          root._fadeOutDone();
      }
    }
  }

  // ------------------------------------------------
  // Panel Content
  Item {
    id: panelContent
    anchors.fill: parent

    // Screen-dependent attachment properties
    // Allow panel content to override allowAttach (e.g., plugin panels)
    readonly property bool allowAttach: {
      if (contentLoader.item && contentLoader.item.allowAttach !== undefined) {
        return contentLoader.item.allowAttach;
      }
      return Settings.data.ui.panelsAttachedToBar || root.forceAttachToBar;
    }
    readonly property bool allowAttachToBar: {
      if (!(Settings.data.ui.panelsAttachedToBar || root.forceAttachToBar)) {
        return false;
      }

      // A panel can only be attached to a bar if there is a bar on that screen
      return BarService.hasBarOnScreen(root.screen?.name || "");
    }

    // Edge detection - detect if panel is touching screen edges
    readonly property bool touchingLeftEdge: allowAttach && panelBackground.x <= (isFramed ? frameThickness + root.barMarginH + 1 : 1)
    readonly property bool touchingRightEdge: allowAttach && (panelBackground.x + panelBackground.width) >= (root.width - (isFramed ? frameThickness + root.barMarginH + 1 : 1))
    readonly property bool touchingTopEdge: allowAttach && panelBackground.y <= (isFramed ? frameThickness + root.barMarginV + 1 : 1)
    readonly property bool touchingBottomEdge: allowAttach && (panelBackground.y + panelBackground.height) >= (root.height - (isFramed ? frameThickness + root.barMarginV + 1 : 1))

    // Bar edge detection - detect if panel is touching bar edges (for cases where centered panels snap to bar due to height constraints)
    readonly property bool touchingTopBar: allowAttachToBar && root.barPosition === "top" && !root.barIsVertical && Math.abs(panelBackground.y - (root.barMarginV + root.barHeight)) <= 1
    readonly property bool touchingBottomBar: allowAttachToBar && root.barPosition === "bottom" && !root.barIsVertical && Math.abs((panelBackground.y + panelBackground.height) - (root.height - root.barMarginV - root.barHeight)) <= 1
    readonly property bool touchingLeftBar: allowAttachToBar && root.barPosition === "left" && root.barIsVertical && Math.abs(panelBackground.x - (root.barMarginH + root.barHeight)) <= 1
    readonly property bool touchingRightBar: allowAttachToBar && root.barPosition === "right" && root.barIsVertical && Math.abs((panelBackground.x + panelBackground.width) - (root.width - root.barMarginH - root.barHeight)) <= 1

    // Expose panelBackground for geometry placeholder
    property alias geometryPlaceholder: panelBackground

    // The actual panel background - provides geometry for PanelBackground rendering
    Item {
      id: panelBackground

      // Expose self as panelItem for PanelBackground compatibility
      readonly property var panelItem: panelBackground

      // Store target dimensions (Initialize to 0, set by setPosition())
      property real targetWidth: 0
      property real targetHeight: 0
      property real targetX: root.x
      property real targetY: root.y

      // Track whether dimensions have been initialized (to prevent initial changes from animating)
      property bool dimensionsInitialized: false

      // Set by setPosition() for edge sheets (DESIGN §3.5.1): the panel slides
      // along the edge axis instead of growing.
      property bool slidesAlongEdge: false

      // Determine which edges the panel is closest to for animation direction
      // Use target position (not animated position) to avoid binding loops
      readonly property bool willTouchTopBar: {
        if (!panelContent.allowAttachToBar || root.barPosition !== "top" || root.barIsVertical)
          return false;
        var targetTopBarY = root.barMarginV + root.barHeight;
        return Math.abs(panelBackground.targetY - targetTopBarY) <= 1;
      }
      readonly property bool willTouchBottomBar: {
        if (!panelContent.allowAttachToBar || root.barPosition !== "bottom" || root.barIsVertical)
          return false;
        var targetBottomBarY = root.height - root.barMarginV - root.barHeight - panelBackground.targetHeight;
        return Math.abs(panelBackground.targetY - targetBottomBarY) <= 1;
      }
      readonly property bool willTouchLeftBar: {
        if (!panelContent.allowAttachToBar || root.barPosition !== "left" || !root.barIsVertical)
          return false;
        var targetLeftBarX = root.barMarginH + root.barHeight;
        return Math.abs(panelBackground.targetX - targetLeftBarX) <= 1;
      }
      readonly property bool willTouchRightBar: {
        if (!panelContent.allowAttachToBar || root.barPosition !== "right" || !root.barIsVertical)
          return false;
        var targetRightBarX = root.width - root.barMarginH - root.barHeight - panelBackground.targetWidth;
        return Math.abs(panelBackground.targetX - targetRightBarX) <= 1;
      }
      readonly property bool willTouchTopEdge: panelContent.allowAttach && panelBackground.targetY <= (isFramed ? frameThickness + root.barMarginV + 1 : 1)
      readonly property bool willTouchBottomEdge: panelContent.allowAttach && (panelBackground.targetY + panelBackground.targetHeight) >= (root.height - (isFramed ? frameThickness + root.barMarginV + 1 : 1))
      readonly property bool willTouchLeftEdge: panelContent.allowAttach && panelBackground.targetX <= (isFramed ? frameThickness + root.barMarginH + 1 : 1)
      readonly property bool willTouchRightEdge: panelContent.allowAttach && (panelBackground.targetX + panelBackground.targetWidth) >= (root.width - (isFramed ? frameThickness + root.barMarginH + 1 : 1))

      readonly property bool isActuallyAttachedToAnyEdge: {
        return willTouchTopBar || willTouchBottomBar || willTouchLeftBar || willTouchRightBar || willTouchTopEdge || willTouchBottomEdge || willTouchLeftEdge || willTouchRightEdge;
      }

      readonly property bool animateFromTop: {
        // Non-attached panels always roll down from top
        // Check both the setting and whether panel actually touches any edge
        if (!panelContent.allowAttach || !isActuallyAttachedToAnyEdge) {
          return true;
        }
        // When panel is opening, use effective anchors and calculated positions
        if (!root.isPanelVisible) {
          // Attached to horizontal bar at top
          if (panelContent.allowAttachToBar && root.effectivePanelAnchorTop && !root.barIsVertical) {
            return true;
          }
          // Attached to vertical bar (left/right) - don't animate from top
          // Panels attach to bar if they have allowAttach (with or without explicit anchor)
          var attachedToVerticalBar = panelContent.allowAttachToBar && root.barIsVertical && ((root.effectivePanelAnchorLeft && root.barPosition === "left") || (root.effectivePanelAnchorRight && root.barPosition === "right"));
          if (attachedToVerticalBar) {
            return false;
          }
          // Panel touching left/right/bottom screen edge - animate from that edge instead
          var touchingNonTopEdge = (willTouchLeftEdge || willTouchRightEdge || willTouchBottomEdge) && !willTouchTopBar && !willTouchBottomBar && !willTouchLeftBar && !willTouchRightBar;
          if (touchingNonTopEdge) {
            return false;
          }
          // Panel touching top screen edge (not bar)
          if (willTouchTopEdge && !willTouchTopBar && !willTouchBottomBar && !willTouchLeftBar && !willTouchRightBar) {
            return true;
          }
          // Panel anchored to left/right/bottom edge - animate from that edge instead
          if (root.panelAnchorLeft || root.panelAnchorRight || root.panelAnchorBottom) {
            return false;
          }
          // Attached to top edge
          if (panelContent.allowAttach && root.panelAnchorTop) {
            return true;
          }
          // Default: animate from top (for floating panels with no explicit anchors)
          return true;
        }
        // Panel is visible - use calculated positions
        if (willTouchTopBar) {
          return true;
        }
        if (willTouchTopEdge && !willTouchTopBar && !willTouchBottomBar && !willTouchLeftBar && !willTouchRightBar) {
          return true;
        }
        if (!isActuallyAttachedToAnyEdge) {
          return true;
        }
        return false;
      }
      readonly property bool animateFromBottom: {
        // Non-attached panels always roll down from top, not bottom
        if (!panelContent.allowAttach || !isActuallyAttachedToAnyEdge) {
          return false;
        }
        if (!root.isPanelVisible) {
          // Attached to horizontal bar at bottom
          if (panelContent.allowAttachToBar && root.effectivePanelAnchorBottom && !root.barIsVertical) {
            return true;
          }
          // Attached to vertical bar (left/right) - don't animate from bottom
          var attachedToVerticalBar = panelContent.allowAttachToBar && root.barIsVertical && ((root.effectivePanelAnchorLeft && root.barPosition === "left") || (root.effectivePanelAnchorRight && root.barPosition === "right"));
          if (attachedToVerticalBar) {
            return false;
          }
          // Panel touching bottom screen edge (not bar)
          if (willTouchBottomEdge && !willTouchTopBar && !willTouchBottomBar && !willTouchLeftBar && !willTouchRightBar) {
            return true;
          }
          // Panel anchored to top/left/right edge - don't animate from bottom
          if (root.panelAnchorTop || root.panelAnchorLeft || root.panelAnchorRight) {
            return false;
          }
          // Attached to bottom edge (when bar is vertical, panel can still be anchored to bottom)
          if (panelContent.allowAttach && root.panelAnchorBottom) {
            return true;
          }
          return false;
        }
        if (willTouchBottomBar) {
          return true;
        }
        if (willTouchBottomEdge && !willTouchTopBar && !willTouchBottomBar && !willTouchLeftBar && !willTouchRightBar) {
          return true;
        }
        return false;
      }
      readonly property bool animateFromLeft: {
        // Non-attached panels always roll down from top, not left
        if (!panelContent.allowAttach || !isActuallyAttachedToAnyEdge) {
          return false;
        }
        if (!root.isPanelVisible) {
          // Attached to vertical bar on left - must verify bar is actually on left
          if (panelContent.allowAttachToBar && root.effectivePanelAnchorLeft && root.barIsVertical && root.barPosition === "left") {
            return true;
          }
          // Panel touching left screen edge (not bar)
          if (willTouchLeftEdge && !willTouchTopBar && !willTouchBottomBar && !willTouchLeftBar && !willTouchRightBar) {
            return true;
          }
          // Panel anchored to left edge - animate from left
          // Takes precedence over top/bottom when bar is vertical
          if (root.panelAnchorLeft) {
            return true;
          }
          return false;
        }
        if (willTouchTopBar || willTouchBottomBar) {
          return false;
        }
        if (willTouchLeftBar) {
          return true;
        }
        if (willTouchTopEdge || willTouchBottomEdge) {
          return false;
        }
        if (willTouchLeftEdge && !willTouchLeftBar && !willTouchTopBar && !willTouchBottomBar && !willTouchRightBar) {
          return true;
        }
        return false;
      }
      readonly property bool animateFromRight: {
        // Non-attached panels always roll down from top, not right
        if (!panelContent.allowAttach || !isActuallyAttachedToAnyEdge) {
          return false;
        }
        if (!root.isPanelVisible) {
          // Attached to vertical bar on right - must verify bar is actually on right
          if (panelContent.allowAttachToBar && root.effectivePanelAnchorRight && root.barIsVertical && root.barPosition === "right") {
            return true;
          }
          // Panel touching right screen edge (not bar)
          if (willTouchRightEdge && !willTouchTopBar && !willTouchBottomBar && !willTouchLeftBar && !willTouchRightBar) {
            return true;
          }
          // Panel anchored to right edge - animate from right
          // Takes precedence over top/bottom when bar is vertical
          if (root.panelAnchorRight) {
            return true;
          }
          return false;
        }
        if (willTouchTopBar || willTouchBottomBar) {
          return false;
        }
        if (willTouchRightBar) {
          return true;
        }
        if (willTouchTopEdge || willTouchBottomEdge) {
          return false;
        }
        if (willTouchRightEdge && !willTouchLeftBar && !willTouchTopBar && !willTouchBottomBar && !willTouchRightBar) {
          return true;
        }
        return false;
      }

      // Determine animation axis based on which edge is closest
      // Priority: horizontal edges (top/bottom) take precedence over vertical edges (left/right)
      // This prevents diagonal animations when panel is attached to a corner
      // Use reactive values here - they're evaluated BEFORE isPanelVisible becomes true
      // Arrow popups never grow/shrink — they fade and slide along the
      // anchor edge instead (DESIGN §3.2, §1.7)
      readonly property bool shouldAnimateWidth: !root.useArrowPopup && !slidesAlongEdge && !shouldAnimateHeight && (animateFromLeft || animateFromRight)
      readonly property bool shouldAnimateHeight: !root.useArrowPopup && !slidesAlongEdge && (animateFromTop || animateFromBottom)

      // Current animated width/height (referenced by x/y for right/bottom positioning)
      readonly property real currentWidth: {
        if (isClosing && opacityFadeComplete && shouldAnimateWidth)
          return 0;
        if (isClosing || isPanelVisible)
          return targetWidth;
        // If not animating width, start at target (no visual change)
        // If animating width, start at 0 (will animate to target)
        return shouldAnimateWidth ? 0 : targetWidth;
      }
      readonly property real currentHeight: {
        if (isClosing && opacityFadeComplete && shouldAnimateHeight)
          return 0;
        if (isClosing || isPanelVisible)
          return targetHeight;
        // If not animating height, start at target (no visual change)
        // If animating height, start at 0 (will animate to target)
        return shouldAnimateHeight ? 0 : targetHeight;
      }

      width: currentWidth
      height: currentHeight

      x: {
        // Edge sheets slide along the edge axis: the sheet starts a full width
        // beyond its target edge and animates x to the target (§3.5.1).
        if (slidesAlongEdge) {
          if (root.isClosing || !isPanelVisible)
            return root.edgeSheetEdge === "right" ? targetX + targetWidth : targetX - targetWidth;
          return targetX;
        }
        // Arrow popups carry the anchored reveal offset (§1.7).
        if (root.useArrowPopup)
          return targetX + root.revealDX;
        // Offset x to make panel grow/shrink from the appropriate edge
        // Use CACHED values to prevent recalculation during animation
        if (root.cachedAnimateFromRight && root.cachedShouldAnimateWidth) {
          // Keep the RIGHT edge fixed at its target position
          var targetRightEdge = targetX + targetWidth;
          return targetRightEdge - width;
        }
        return targetX;
      }

      Behavior on x {
        // Only animate the closed↔open slide. While !isPanelVisible the
        // off-screen position must snap instantly — otherwise the Behavior
        // retargets mid-flight and the sheet sweeps across the screen.
        enabled: panelBackground.slidesAlongEdge && !PanelService.closedImmediately && root.isPanelVisible
        NAnim {
          // DESIGN §3.5.1: slide in on motionEnter, out on the shorter motionExit
          duration: root.isClosing ? Style.motionExit : Style.motionEnter
          curve: "out"

          onRunningChanged: {
            // Edge sheets have no size animation to serialize against, so the
            // close sequence finishes once the slide-out completes.
            if (!running && root.isClosing && panelBackground.slidesAlongEdge)
              Qt.callLater(root.finalizeClose);
          }
        }
      }
      y: {
        // Arrow popups carry the anchored reveal offset (§1.7).
        if (root.useArrowPopup)
          return targetY + root.revealDY;
        // Offset y to make panel grow/shrink from the appropriate edge
        // Use CACHED values to prevent recalculation during animation
        if (root.cachedAnimateFromBottom && root.cachedShouldAnimateHeight) {
          // Keep the BOTTOM edge fixed at its target position
          var targetBottomEdge = targetY + targetHeight;
          return targetBottomEdge - height;
        }
        return targetY;
      }

      Behavior on width {
        enabled: !PanelService.closedImmediately
        NAnim {
          id: widthAnimation
          // Use 0ms if dimensions not initialized to prevent initial changes from animating
          // Opening grows on motionEnter, closing shrinks on motionExit, and
          // content resizes in between use motionExpand; 0 when this axis does
          // not animate.
          duration: !panelBackground.dimensionsInitialized ? 0 : (root.isOpening && !panelBackground.shouldAnimateWidth) ? 0 : root.isOpening ? Style.motionEnter : (root.isClosing && !panelBackground.shouldAnimateWidth) ? 0 : root.isClosing ? Style.motionExit : Style.motionExpand
          // DESIGN §1.7: growing and content resizes on "expand", the shrink on "out"
          curve: root.isClosing ? "out" : "expand"

          onRunningChanged: {
            // Safety: Zero-duration animation handling
            if (!running && duration === 0) {
              if (root.isClosing && panelBackground.width === 0 && panelBackground.shouldAnimateWidth) {
                Logger.d("SmartPanel", "Zero-duration width animation - finalizing", root.objectName);
                Qt.callLater(root.finalizeClose);
              }
              return;
            }

            // When width shrink completes during close, finalize
            if (!running && root.isClosing && panelBackground.width === 0 && panelBackground.shouldAnimateWidth) {
              Qt.callLater(root.finalizeClose);
            }
          }
        }
      }

      Behavior on height {
        enabled: !PanelService.closedImmediately
        NAnim {
          id: heightAnimation
          // Use 0ms if dimensions not initialized to prevent initial changes from animating
          // Opening grows on motionEnter, closing shrinks on motionExit, and
          // content resizes in between use motionExpand; 0 when this axis does
          // not animate.
          duration: !panelBackground.dimensionsInitialized ? 0 : (root.isOpening && !panelBackground.shouldAnimateHeight) ? 0 : root.isOpening ? Style.motionEnter : (root.isClosing && !panelBackground.shouldAnimateHeight) ? 0 : root.isClosing ? Style.motionExit : Style.motionExpand
          // DESIGN §1.7: growing and content resizes on "expand", the shrink on "out"
          curve: root.isClosing ? "out" : "expand"

          onRunningChanged: {
            // Safety: Zero-duration animation handling
            if (!running && duration === 0) {
              if (root.isClosing && panelBackground.height === 0 && panelBackground.shouldAnimateHeight) {
                Logger.d("SmartPanel", "Zero-duration height animation - finalizing", root.objectName);
                Qt.callLater(root.finalizeClose);
              }
              return;
            }

            // When height shrink completes during close, finalize
            if (!running && root.isClosing && panelBackground.height === 0 && panelBackground.shouldAnimateHeight) {
              Qt.callLater(root.finalizeClose);
            }
          }
        }
      }

      // Corner states for PanelBackground to read
      // State -1: No radius (flat/square corner)
      // State 0: Normal (inner curve)
      // State 1: Horizontal inversion (outer curve on X-axis)
      // State 2: Vertical inversion (outer curve on Y-axis)

      // Smart corner state calculation based on bar attachment and edge touching
      // Edge sheets (§3.5.1) are square: all corners are state -1.
      property int topLeftCornerState: root.squareCorners ? -1 : cornerState_topLeftCornerState()

      function cornerState_topLeftCornerState() {
        // If bar is not visible, don't show outer corners based on bar attachment
        if (!root.barShouldShow) {
          // Only check edge touching, not bar touching
          var edgeInverted = panelContent.allowAttach && (panelContent.touchingLeftEdge || panelContent.touchingTopEdge);
          if (edgeInverted) {
            if (panelContent.touchingLeftEdge && panelContent.touchingTopEdge)
              return 0; // Both edges: no inversion (normal rounded corner)
            if (panelContent.touchingLeftEdge)
              return 2; // Left edge: vertical inversion
            if (panelContent.touchingTopEdge)
              return 1; // Top edge: horizontal inversion
          }
          return 0;
        }

        var barTouchInverted = panelContent.touchingTopBar || panelContent.touchingLeftBar;
        // Invert if touching either edge that forms this corner (left OR top), regardless of bar position
        var edgeInverted = panelContent.allowAttach && (panelContent.touchingLeftEdge || panelContent.touchingTopEdge);

        if (barTouchInverted || edgeInverted) {
          // Determine inversion direction based on which edge is touched
          if (panelContent.touchingLeftEdge && panelContent.touchingTopEdge)
            return 0; // Both edges: no inversion (normal rounded corner)
          if (panelContent.touchingLeftEdge)
            return 2; // Left edge: vertical inversion
          if (panelContent.touchingTopEdge)
            return 1; // Top edge: horizontal inversion
          return root.barIsVertical ? 2 : 1;
        }
        return 0;
      }

      // Edge sheets (§3.5.1) are square: all corners are state -1.
      property int topRightCornerState: root.squareCorners ? -1 : cornerState_topRightCornerState()

      function cornerState_topRightCornerState() {
        // If bar is not visible, don't show outer corners based on bar attachment
        if (!root.barShouldShow) {
          // Only check edge touching, not bar touching
          var edgeInverted = panelContent.allowAttach && (panelContent.touchingRightEdge || panelContent.touchingTopEdge);
          if (edgeInverted) {
            if (panelContent.touchingRightEdge && panelContent.touchingTopEdge)
              return 0; // Both edges: no inversion (normal rounded corner)
            if (panelContent.touchingRightEdge)
              return 2; // Right edge: vertical inversion
            if (panelContent.touchingTopEdge)
              return 1; // Top edge: horizontal inversion
          }
          return 0;
        }

        var barTouchInverted = panelContent.touchingTopBar || panelContent.touchingRightBar;
        // Invert if touching either edge that forms this corner (right OR top), regardless of bar position
        var edgeInverted = panelContent.allowAttach && (panelContent.touchingRightEdge || panelContent.touchingTopEdge);

        if (barTouchInverted || edgeInverted) {
          // Determine inversion direction based on which edge is touched
          if (panelContent.touchingRightEdge && panelContent.touchingTopEdge)
            return 0; // Both edges: no inversion (normal rounded corner)
          if (panelContent.touchingRightEdge)
            return 2; // Right edge: vertical inversion
          if (panelContent.touchingTopEdge)
            return 1; // Top edge: horizontal inversion
          return root.barIsVertical ? 2 : 1;
        }
        return 0;
      }

      // Edge sheets (§3.5.1) are square: all corners are state -1.
      property int bottomLeftCornerState: root.squareCorners ? -1 : cornerState_bottomLeftCornerState()

      function cornerState_bottomLeftCornerState() {
        // If bar is not visible, don't show outer corners based on bar attachment
        if (!root.barShouldShow) {
          // Only check edge touching, not bar touching
          var edgeInverted = panelContent.allowAttach && (panelContent.touchingLeftEdge || panelContent.touchingBottomEdge);
          if (edgeInverted) {
            if (panelContent.touchingLeftEdge && panelContent.touchingBottomEdge)
              return 0; // Both edges: no inversion (normal rounded corner)
            if (panelContent.touchingLeftEdge)
              return 2; // Left edge: vertical inversion
            if (panelContent.touchingBottomEdge)
              return 1; // Bottom edge: horizontal inversion
          }
          return 0;
        }

        var barTouchInverted = panelContent.touchingBottomBar || panelContent.touchingLeftBar;
        // Invert if touching either edge that forms this corner (left OR bottom), regardless of bar position
        var edgeInverted = panelContent.allowAttach && (panelContent.touchingLeftEdge || panelContent.touchingBottomEdge);

        if (barTouchInverted || edgeInverted) {
          // Determine inversion direction based on which edge is touched
          if (panelContent.touchingLeftEdge && panelContent.touchingBottomEdge)
            return 0; // Both edges: no inversion (normal rounded corner)
          if (panelContent.touchingLeftEdge)
            return 2; // Left edge: vertical inversion
          if (panelContent.touchingBottomEdge)
            return 1; // Bottom edge: horizontal inversion
          return root.barIsVertical ? 2 : 1;
        }
        return 0;
      }

      // Edge sheets (§3.5.1) are square: all corners are state -1.
      property int bottomRightCornerState: root.squareCorners ? -1 : cornerState_bottomRightCornerState()

      function cornerState_bottomRightCornerState() {
        // If bar is not visible, don't show outer corners based on bar attachment
        if (!root.barShouldShow) {
          // Only check edge touching, not bar touching
          var edgeInverted = panelContent.allowAttach && (panelContent.touchingRightEdge || panelContent.touchingBottomEdge);
          if (edgeInverted) {
            if (panelContent.touchingRightEdge && panelContent.touchingBottomEdge)
              return 0; // Both edges: no inversion (normal rounded corner)
            if (panelContent.touchingRightEdge)
              return 2; // Right edge: vertical inversion
            if (panelContent.touchingBottomEdge)
              return 1; // Bottom edge: horizontal inversion
          }
          return 0;
        }

        var barTouchInverted = panelContent.touchingBottomBar || panelContent.touchingRightBar;
        // Invert if touching either edge that forms this corner (right OR bottom), regardless of bar position
        var edgeInverted = panelContent.allowAttach && (panelContent.touchingRightEdge || panelContent.touchingBottomEdge);

        if (barTouchInverted || edgeInverted) {
          // Determine inversion direction based on which edge is touched
          if (panelContent.touchingRightEdge && panelContent.touchingBottomEdge)
            return 0; // Both edges: no inversion (normal rounded corner)
          if (panelContent.touchingRightEdge)
            return 2; // Right edge: vertical inversion
          if (panelContent.touchingBottomEdge)
            return 1; // Bottom edge: horizontal inversion
          return root.barIsVertical ? 2 : 1;
        }
        return 0;
      }

      // MouseArea to catch clicks on the panel and prevent them from reaching the background
      // This prevents closing the panel when clicking inside it
      MouseArea {
        anchors.fill: parent
        acceptedButtons: Qt.LeftButton | Qt.RightButton | Qt.MiddleButton
        z: -1 // Behind content, but on the panel background
        onClicked: mouse => {
          mouse.accepted = true; // Accept and ignore - prevents propagation to background
        }
      }
    }

    // Panel top content: Text, icons, etc...
    Loader {
      id: contentLoader
      objectName: "contentLoader"
      // Keep-alive panels hold their content across close/open cycles — and
      // build it while hidden: activating only on first open made the first
      // open pay the full incubation cost (settings: ~3 s of placeholder
      // gaps). finishOpen() early-returns when the panel isn't open, so the
      // preload stays invisible.
      active: isPanelOpen || root.keepContentAlive
      asynchronous: root.keepContentAlive
      x: panelBackground.x
      y: panelBackground.y
      width: panelBackground.width
      height: panelBackground.height
      sourceComponent: root.panelContent

      onLoaded: {
        root._contentReady = true;
        // Wait for contentPreferredWidth/Height to be available before making visible
        Qt.callLater(root.finishOpen);
      }
      onItemChanged: {
        if (contentLoader.item === null)
          root._contentReady = false;
      }
      onActiveChanged: {
        if (!contentLoader.active)
          root._contentReady = false;
      }
    }
  }

  Component.onCompleted: {
    PanelService.registerPanel(root);
  }
  Component.onDestruction: PanelService.unregisterPanel(root)
}

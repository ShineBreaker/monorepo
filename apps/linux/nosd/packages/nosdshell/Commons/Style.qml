pragma Singleton

import QtQuick
import Quickshell
import qs.Services.Power

Singleton {
  id: root

  // Font size (points; DDE base = 9pt)
  readonly property real fontSizeXXS: 7
  readonly property real fontSizeXS: 8
  readonly property real fontSizeS: 8.5
  readonly property real fontSizeM: 9
  readonly property real fontSizeL: 10.5
  readonly property real fontSizeXL: 12
  readonly property real fontSizeXXL: 14
  readonly property real fontSizeXXXL: 18

  // Font weight
  readonly property int fontWeightLight: 300
  readonly property int fontWeightNormal: 400 // Qt Font.Normal; same value as fontWeightRegular
  readonly property int fontWeightRegular: 400
  readonly property int fontWeightMedium: 500
  readonly property int fontWeightSemiBold: 600
  readonly property int fontWeightBold: 700

  // Legacy container radii (deprecated aliases for 3rd-party plugin compat; first-party code uses radiusRow/Item/Popup/Window/Micro)
  readonly property int radiusXXXS: Math.round(2 * Settings.data.general.radiusRatio)
  readonly property int radiusXXS: Math.round(2 * Settings.data.general.radiusRatio)
  readonly property int radiusXS: Math.round(4 * Settings.data.general.radiusRatio)
  readonly property int radiusS: Math.round(6 * Settings.data.general.radiusRatio)
  readonly property int radiusM: Math.round(8 * Settings.data.general.radiusRatio)
  readonly property int radiusL: Math.round(12 * Settings.data.general.radiusRatio)

  // Legacy input radii (deprecated aliases)
  readonly property int iRadiusXXXS: Math.round(2 * Settings.data.general.iRadiusRatio)
  readonly property int iRadiusXXS: Math.round(2 * Settings.data.general.iRadiusRatio)
  readonly property int iRadiusXS: Math.round(4 * Settings.data.general.iRadiusRatio)
  readonly property int iRadiusS: Math.round(6 * Settings.data.general.iRadiusRatio)
  readonly property int iRadiusM: Math.round(8 * Settings.data.general.iRadiusRatio)
  readonly property int iRadiusL: Math.round(12 * Settings.data.general.iRadiusRatio)

  readonly property int screenRadius: Math.round(20 * Settings.data.general.screenRadiusRatio)

  // Border & focus ring (DESIGN §1.2, §1.11)
  readonly property int borderS: Math.max(1, Math.round(1 * uiScaleRatio))
  readonly property int borderM: Math.max(1, Math.round(2 * uiScaleRatio))
  readonly property int borderL: Math.max(1, Math.round(3 * uiScaleRatio))
  readonly property real focusRingWidth: 1.5
  readonly property real focusRingOffset: 1
  readonly property real focusHaloLight: 3
  readonly property real focusHaloDark: 4
  readonly property real focusHaloAlphaLight: 0.25
  readonly property real focusHaloAlphaDark: 0.35

  // Margins & spacing (4 px global grid + Gestalt nesting, DESIGN §1.12)
  // marginXXXS (1 px) & marginXXS (2 px) are structural micro-steps only, never layout gaps.
  readonly property int marginXXXS: Math.round(1 * uiScaleRatio)
  readonly property int marginXXS: Math.round(2 * uiScaleRatio)
  readonly property int marginXS: Math.round(4 * uiScaleRatio)
  readonly property int marginS: Math.round(8 * uiScaleRatio)
  readonly property int marginM: Math.round(12 * uiScaleRatio)
  readonly property int marginL: Math.round(16 * uiScaleRatio)
  readonly property int marginXL: Math.round(24 * uiScaleRatio)
  readonly property int marginXXL: Math.round(32 * uiScaleRatio)

  // Gestalt semantic aliases (L0 atomic .. L5 module)
  readonly property int spaceAtomic: marginXS
  readonly property int spaceControl: marginS
  readonly property int spaceRow: marginM
  readonly property int spaceGroup: marginL
  readonly property int spaceSection: marginXL
  readonly property int spaceModule: marginXXL

  // Double margins, for proper container sizing only (e.g. height: id.implicitHeight + Style.margin2M)
  readonly property int margin2XXXS: marginXXXS * 2
  readonly property int margin2XXS: marginXXS * 2
  readonly property int margin2XS: marginXS * 2
  readonly property int margin2S: marginS * 2
  readonly property int margin2M: marginM * 2
  readonly property int margin2L: marginL * 2
  readonly property int margin2XL: marginXL * 2
  readonly property int margin2XXL: marginXXL * 2

  // Disabled state opacity (MD3 38%, aligned across Shell / GTK / Kvantum)
  readonly property real disabledOpacity: 0.38

  // Opacity
  readonly property real opacityNone: 0.0
  readonly property real opacityLight: 0.25
  readonly property real opacityMedium: 0.5
  readonly property real opacityHeavy: 0.75
  readonly property real opacityAlmost: 0.95
  readonly property real opacityFull: 1.0

  readonly property real effectivePanelOpacity: PerformanceModeState.performanceMode ? 1.0 : Colors.adaptiveOpacity(Settings.data.ui.panelBackgroundOpacity)
  readonly property real effectiveBarOpacity: PerformanceModeState.performanceMode ? 1.0 : Settings.data.bar.backgroundOpacity

  // Shadows
  // general.shadowStrength (0-2, DESIGN §1.6) scales shadow opacity globally
  readonly property real shadowOpacity: Math.min(1, 0.85 * Settings.data.general.shadowStrength)
  readonly property real shadowBlur: 1.0
  readonly property int shadowBlurMax: 40
  function _shadowScale(alpha) {
    return Math.min(1, alpha * Settings.data.general.shadowStrength);
  }
  readonly property real shadowHorizontalOffset: Settings.data.general.shadowOffsetX
  readonly property real shadowVerticalOffset: Settings.data.general.shadowOffsetY

  // Generic durations (ms) — legacy upstream callers and drag-follow only;
  // new code reads the §1.7 tokens below (DESIGN §1.7).
  readonly property int animationFaster: _motion(75)
  readonly property int animationFast: _motion(150)
  readonly property int animationNormal: _motion(300)
  readonly property int animationSlow: _motion(450)
  readonly property int animationSlowest: _motion(750)

  // Delays
  readonly property int tooltipDelay: 300
  readonly property int tooltipDelayLong: 1200
  readonly property int pillDelay: 500
  // How long an auto-hiding bar pill stays expanded before it folds
  readonly property int pillAutoHideDelay: 2500

  // Widgets base size (4 px grid)
  readonly property real baseWidgetSize: 32
  readonly property real sliderWidth: 200
  readonly property int checkBoxSize: Math.round(16 * uiScaleRatio)
  readonly property int scrollbarHandleWidth: Math.round(4 * uiScaleRatio)
  readonly property int buttonHeight: Math.round(32 * uiScaleRatio * Settings.data.ui.rowHeightScale)
  readonly property int sliderGrooveHeight: Math.max(2, Math.round(2 * uiScaleRatio))
  readonly property int sliderKnobSize: Math.max(4, Math.round(12 * uiScaleRatio / 2) * 2)
  readonly property int sliderImplicitHeight: Math.round(24 * uiScaleRatio)

  readonly property real uiScaleRatio: Settings.data.general.scaleRatio

  // Bar Height
  // Efficient (DDE taskbar) mode: thickness = dock.iconSize x 1.2 (36 -> 43), density is inert
  // Single taskbar position for both modes (DDE "one taskbar"); bar.position is compat data.
  readonly property string _barEffectivePosition: Settings.data.dock.position
  readonly property bool _barEffectiveVertical: _barEffectivePosition === "left" || _barEffectivePosition === "right"
  readonly property real barHeight: {
    if (Settings.data.dock.mode === "efficient")
      return Math.round(Settings.data.dock.iconSize * 1.2);
    let h;
    switch (Settings.data.bar.density) {
    case "mini":
      h = _barEffectiveVertical ? 23 : 21;
      break;
    case "compact":
      h = _barEffectiveVertical ? 27 : 25;
      break;
    case "comfortable":
      h = _barEffectiveVertical ? 39 : 37;
      break;
    case "spacious":
      h = _barEffectiveVertical ? 49 : 47;
      break;
    default:
    case "default":
      h = _barEffectiveVertical ? 33 : 31;
    }
    return toOdd(h);
  }

  // Capsule Height
  // Note: capsule must always be smaller than barHeight to account for border rendering
  // Qt Quick Rectangle borders are drawn centered on edges (half inside, half outside)
  readonly property real capsuleHeight: {
    if (Settings.data.dock.mode === "efficient")
      return Math.round(Settings.data.dock.iconSize);
    let h;
    switch (Settings.data.bar.density) {
    case "mini":
      h = Math.round(barHeight * 0.90);
      break;
    case "compact":
      h = Math.round(barHeight * 0.85);
      break;
    case "comfortable":
      h = Math.round(barHeight * 0.75);
      break;
    case "spacious":
      h = Math.round(barHeight * 0.65);
      break;
    default:
      h = Math.round(barHeight * 0.82);
      break;
    }
    return toOdd(h);
  }

  // The base/default font size for all texts in the bar
  readonly property real _barBaseFontSize: Math.max(1, (Style.barHeight / Style.capsuleHeight) * Style.fontSizeXXS)
  readonly property real barFontSize: _barEffectiveVertical ? _barBaseFontSize * 0.9 * Settings.data.bar.fontScale : _barBaseFontSize * Settings.data.bar.fontScale

  // Efficient mode never draws capsules (DESIGN §3.1.3: no capsules on the taskbar)
  readonly property color capsuleColor: (Settings.data.dock.mode === "efficient" || !Settings.data.bar.showCapsule) ? "transparent" : Qt.alpha(Settings.data.bar.capsuleColorKey !== "none" ? Colors.resolveColorKey(Settings.data.bar.capsuleColorKey) : Colors.mSurfaceVariant, Settings.data.bar.capsuleOpacity)

  readonly property color capsuleBorderColor: (Settings.data.dock.mode !== "efficient" && Settings.data.bar.showOutline) ? Colors.mPrimary : "transparent"
  readonly property int capsuleBorderWidth: Settings.data.bar.showOutline ? Style.borderS : 0

  readonly property color boxBorderColor: Settings.data.ui.boxBorderEnabled ? Colors.mOutline : "transparent"

  // Pixel-perfect utility for centering content without subpixel positioning
  function pixelAlignCenter(containerSize, contentSize) {
    return Math.round((containerSize - contentSize) / 2);
  }

  // Ensures a number is always odd (rounds down to nearest odd)
  function toOdd(n) {
    return Math.floor(n / 2) * 2 + 1;
  }

  // Ensures a number is always even (rounds down to nearest even)
  function toEven(n) {
    return Math.floor(n / 2) * 2;
  }

  // Get bar height for a specific density and orientation
  function getBarHeightForDensity(density, isVertical) {
    let h;
    switch (density) {
    case "mini":
      h = isVertical ? 23 : 21;
      break;
    case "compact":
      h = isVertical ? 27 : 25;
      break;
    case "comfortable":
      h = isVertical ? 39 : 37;
      break;
    case "spacious":
      h = isVertical ? 49 : 47;
      break;
    default:
    case "default":
      h = isVertical ? 33 : 31;
    }
    return toOdd(h);
  }

  // Get capsule height for a specific density and bar height
  function getCapsuleHeightForDensity(density, barHeight) {
    let h;
    switch (density) {
    case "mini":
      h = Math.round(barHeight * 0.90);
      break;
    case "compact":
      h = Math.round(barHeight * 0.85);
      break;
    case "comfortable":
      h = Math.round(barHeight * 0.75);
      break;
    case "spacious":
      h = Math.round(barHeight * 0.65);
      break;
    default:
      h = Math.round(barHeight * 0.82);
      break;
    }
    return toOdd(h);
  }

  // Get bar font size for a specific bar height, capsule height, and orientation
  function getBarFontSizeForDensity(barHeight, capsuleHeight, isVertical) {
    const baseFontSize = Math.max(1, (barHeight / capsuleHeight) * Style.fontSizeXXS);
    return isVertical ? baseFontSize * 0.9 * Settings.data.bar.fontScale : baseFontSize * Settings.data.bar.fontScale;
  }

  // Convenience functions for per-screen bar sizing
  function getBarHeightForScreen(screenName) {
    if (Settings.data.dock.mode === "efficient")
      return Math.round(Settings.data.dock.iconSize * 1.2);
    var density = Settings.getBarDensityForScreen(screenName);
    var position = Settings.getBarPositionForScreen(screenName);
    var isVertical = position === "left" || position === "right";
    return getBarHeightForDensity(density, isVertical);
  }

  function getCapsuleHeightForScreen(screenName) {
    if (Settings.data.dock.mode === "efficient")
      return Math.round(Settings.data.dock.iconSize);
    var barHeight = getBarHeightForScreen(screenName);
    var density = Settings.getBarDensityForScreen(screenName);
    return getCapsuleHeightForDensity(density, barHeight);
  }

  function getBarFontSizeForScreen(screenName) {
    var barHeight = getBarHeightForScreen(screenName);
    var capsuleHeight = getCapsuleHeightForScreen(screenName);
    var position = Settings.getBarPositionForScreen(screenName);
    var isVertical = position === "left" || position === "right";
    return getBarFontSizeForDensity(barHeight, capsuleHeight, isVertical);
  }

  // ----------------------------------------------------------------
  // DDE 15 tokens (DESIGN.md §1.4–1.7, §3)
  // ----------------------------------------------------------------

  // Radii — concentric scale {0, 2, 4, 6, 8, 12} (DESIGN §1.4)
  readonly property int radiusNone: 0
  readonly property int radiusMicro: Math.round(2 * Settings.data.general.radiusRatio)
  readonly property int radiusRow: Math.round(4 * Settings.data.general.radiusRatio)
  readonly property int radiusItem: Math.round(6 * Settings.data.general.radiusRatio)
  readonly property int radiusPopup: Math.round(8 * Settings.data.general.radiusRatio)
  readonly property int radiusWindow: Math.round(12 * Settings.data.general.radiusRatio)
  readonly property int radiusLarge: radiusWindow

  // Arrow popups (DockPopupWindow geometry)
  readonly property int popupArrowWidth: 18
  readonly property int popupArrowHeight: 10
  readonly property int popupGap: 2

  // Scrollable content inside an applet popup caps at a fixed viewport and
  // scrolls internally — the popup never grows per row
  // (gxde-dock/plugins/network/item/applet/wirelesslist.cpp:39,289 MAX_HEIGHT=300).
  readonly property int popupListMaxHeight: Math.round(300 * uiScaleRatio)

  // DDE menu row metrics: 32 px rows, padded 16 px on each side (4 px grid)
  readonly property int menuItemPadding: Math.round(16 * uiScaleRatio)
  // Context-menu surface metrics — port values (deepin-menu sizes rows from
  // the font); NContextMenu's width is the canonical menu width.
  readonly property int menuWidth: 180
  readonly property int menuItemHeight: 32

  // Capsule radius — only the switch (height/2=10) and NButton (height/2=16) may use it (DESIGN §1.4, §7)
  readonly property int radiusPill: 16

  // Shadows — feed into NDropShadow (DESIGN §1.6). Two layers per surface:
  // `contact` hugs the outline, `key` lifts it; drawn outside the silhouette
  // only. Values {blur, x, y, alpha} from open-claude-ui cds-theme.css:114-119
  // (light) and :327-331 (dark x 0.6, the backdrop here is a wallpaper, not a
  // near-black canvas). Alphas pass through _shadowScale so
  // general.shadowStrength acts globally.
  function _shadowLayer(l) {
    return {
      "blur": l[0],
      "x": l[1],
      "y": l[2],
      "color": Qt.rgba(0, 0, 0, _shadowScale(l[3]))
    };
  }
  function _shadowPair(dark, lightContact, lightKey, darkContact, darkKey) {
    return {
      "contact": _shadowLayer(dark ? darkContact : lightContact),
      "key": _shadowLayer(dark ? darkKey : lightKey)
    };
  }
  // Popover: arrow popups, menus, tooltips, dropdown lists.
  readonly property var shadowPopup: _shadowPair(Colors.shellIsDark, [6, 0, 2, 0.08], [24, 0, 8, 0.12], [8, 0, 2, 0.27], [28, 0, 8, 0.39])
  // Light menus are light surfaces whatever the shell mode.
  readonly property var shadowMenuLight: _shadowPair(false, [6, 0, 2, 0.08], [24, 0, 8, 0.12], [], [])
  // shadow-lg: dialogs.
  readonly property var shadowDialog: _shadowPair(Colors.shellIsDark, [8, 0, 4, 0.06], [28, 0, 12, 0.08], [8, 0, 4, 0.30], [36, 0, 16, 0.24])
  // shadow-lg turned horizontal: the control centre casts to the left only
  // (DESIGN §3.5.1, frame.cpp:151-154).
  readonly property var shadowControlCenter: _shadowPair(Colors.shellIsDark, [8, -4, 0, 0.06], [28, -12, 0, 0.08], [8, -4, 0, 0.30], [36, -16, 0, 0.24])
  // shadow-md: transient surfaces (bubbles, toasts, OSD) follow their own
  // light/dark form (§1.2 ui.transientSurface).
  readonly property var shadowBubble: _shadowPair(Colors.transientIsDark, [4, 0, 2, 0.05], [16, 0, 6, 0.08], [4, 0, 2, 0.24], [16, 0, 6, 0.24])
  readonly property var shadowOsd: shadowBubble
  // Margin a popup window keeps around its body so the popup shadow is not
  // clipped by the surface edge: the farthest key-layer reach (blur plus
  // offset, dark values) plus the 2 px NDropShadow adds.
  readonly property int popupShadowInset: 28 + 8 + 2

  // DDialog (DESIGN §3.11): 380 wide normally, up to 640 when the content needs
  // it -- the first-run wizard is the wide one. The 48 px leading icon and the
  // 5 px gap between the title and the message come from the DDialog top layout
  // (ddialog.cpp:80-85, textLayout spacing).
  readonly property int dialogWidth: Math.round(640 * uiScaleRatio)
  readonly property int dialogNarrowWidth: Math.round(380 * uiScaleRatio)
  // The wizard's own height: not a DDE constant, sized so the tallest step
  // (Appearance) fits its scroll view without the dialog growing per step.
  readonly property int dialogHeight: Math.round(560 * uiScaleRatio)
  readonly property int dialogIconSize: Math.round(48 * uiScaleRatio)
  readonly property int dialogTitleSpacing: Math.round(8 * uiScaleRatio)
  // DDialog action button height. ddialog.cpp:521 gives every button in the row
  // `setFixedHeight(DIALOG::BUTTON_HEIGHT)`; the constant itself lives in the
  // dde-dtk ddialog header, which is not cloned, so the DDE action-button height
  // of 36 from gxde-session-ui/global_util/constants.h:40 stands in for it.
  readonly property int dialogButtonHeight: Math.round(36 * uiScaleRatio * Settings.data.ui.rowHeightScale)

  // First-run setup wizard (Modules/Panels/SetupWizard) — port UI with no DDE
  // source; metrics sized for the wide DDialog. Section headers get an icon
  // tile in two weights, option pickers a row and a compact chip row.
  readonly property int setupIconTileS: 28
  readonly property int setupIconTileM: 32
  readonly property int setupOptionRowHeight: 40
  readonly property int setupOptionChipHeight: 32
  readonly property int setupSwatchDotSize: 14
  readonly property int setupSchemeCardHeight: 50
  // Wallpaper step: preview area, empty-state icon, gallery strip, selection
  // badge, empty-gallery info card.
  readonly property int setupWallpaperPreviewHeight: 180
  readonly property int setupEmptyIconSize: 64
  readonly property int setupWallpaperStripHeight: 92
  readonly property int setupInfoCardHeight: 80
  // Welcome-step logo and its blurred halo.
  readonly property int setupLogoSize: 110
  readonly property int setupLogoHaloSize: 120

  // Motion — DESIGN §1.7 (CDS). Every duration goes through _motion(): 0 when
  // reduceMotion, divided by general.animationSpeed otherwise; panel-class
  // motions take the shorter noBlurMs when blur is off (framewidget.cpp:172).
  readonly property bool reduceMotion: Settings.data.general.animationDisabled || PerformanceModeState.performanceMode
  function _motion(baseMs, noBlurMs) {
    if (reduceMotion)
      return 0;
    const ms = (noBlurMs !== undefined && !Colors.blurActive) ? noBlurMs : baseMs;
    return Math.round(ms / Settings.data.general.animationSpeed);
  }

  // Duration tiers (open-claude-ui/code-examples/cds-theme.css:218-222).
  // Scripts/test/test-motion-curves.py checks these against CDS.
  readonly property int durFast: _motion(60)
  readonly property int durSnap: _motion(120)
  readonly property int durBase: _motion(200)
  readonly property int durSheet: _motion(300)
  readonly property int durSlow: _motion(450)

  // Curves: easing.bezierCurve lists for Easing.BezierSpline, generated by
  // `Scripts/test/test-motion-curves.py --emit` (lint checks they match).
  // Components never use them directly: NAnim / NColorAnim take a curve
  // name and resolve it through `curves`.
  // open-claude-ui/code-examples/cds-theme.css:204
  readonly property var curveSwift: [0.16, 1, 0.3, 1, 1, 1]
  // open-claude-ui/code-examples/cds-theme.css:205
  readonly property var curveExpand: [0.19, 1, 0.22, 1, 1, 1]
  // open-claude-ui/code-examples/cds-theme.css:206
  readonly property var curveEnter: [0.22, 1, 0.36, 1, 1, 1]
  // open-claude-ui/code-examples/cds-theme.css:207
  readonly property var curveOut: [0.165, 0.84, 0.44, 1, 1, 1]
  // open-claude-ui/code-examples/cds-theme.css:208
  readonly property var curveSnap: [0.32, 0.72, 0, 1, 1, 1]
  // open-claude-ui/code-examples/cds-theme.css:209
  readonly property var curveOvershoot: [0.34, 1.3, 0.64, 1, 1, 1]
  // open-claude-ui/code-examples/cds-theme.css:210
  readonly property var curvePop: [0.34, 1.56, 0.64, 1, 1, 1]
  // open-claude-ui/code-examples/cds-theme.css:211
  readonly property var curvePulse: [0.4, 0, 0.2, 1, 1, 1]
  // open-claude-ui/code-examples/cds-theme.css:212
  readonly property var curveRise: [0.3, 0.7, 0.4, 1, 1, 1]
  // open-claude-ui/code-examples/cds-theme.css:213
  readonly property var curveFall: [0, 0, 0.2, 1, 1, 1]
  // open-claude-ui/code-examples/cds-theme.css:490; ClaudeMotionPresets.ts:184
  readonly property var curveCssEaseOut: [0, 0, 0.58, 1, 1, 1]
  // open-claude-ui/code-examples/cds-theme.css:223,486
  readonly property var curveRelease: [0.0238, 0.082, 0.0476, 0.1371, 0.0714, 0.2459, 0.0952, 0.3547, 0.119, 0.5358, 0.1429, 0.6526, 0.1667, 0.7694, 0.1905, 0.8762, 0.2143, 0.9468, 0.2381, 1.0174, 0.2619, 1.0523, 0.2857, 1.0764, 0.3095, 1.1005, 0.3333, 1.0945, 0.3571, 1.0915, 0.381, 1.0885, 0.4048, 1.0701, 0.4286, 1.0585, 0.4524, 1.0469, 0.4762, 1.0294, 0.5,
    1.0219, 0.5476, 1.007, 0.5952, 0.9958, 0.6429, 0.9914, 0.6905, 0.987, 0.7381, 0.9946, 0.7857, 0.9957, 0.8571, 0.9974, 0.9286, 0.9986, 1, 1]
  // open-claude-ui/code-examples/ClaudeMotionPresets.ts:79-82,173-178
  readonly property var curveSnappy: [0.0167, 0.0148, 0.0334, 0.0162, 0.0501, 0.0445, 0.0745, 0.0859, 0.099, 0.1477, 0.1234, 0.2093, 0.152, 0.2812, 0.1805, 0.3712, 0.2091, 0.4448, 0.2407, 0.5263, 0.2723, 0.6098, 0.3039, 0.6746, 0.338, 0.7445, 0.372, 0.8037, 0.4061, 0.849, 0.4423, 0.8972, 0.4785, 0.9297, 0.5148, 0.955, 0.5528, 0.9816, 0.5909, 0.9942, 0.629,
    1.0046, 0.6687, 1.0154, 0.7085, 1.0169, 0.7482, 1.0189, 0.7895, 1.0209, 0.8307, 1.0198, 0.872, 1.0167, 0.9147, 1.0135, 0.9573, 1.0056, 1, 1]
  readonly property var curves: ({
                                   "swift": curveSwift,
                                   "expand": curveExpand,
                                   "enter": curveEnter,
                                   "out": curveOut,
                                   "snap": curveSnap,
                                   "overshoot": curveOvershoot,
                                   "pop": curvePop,
                                   "pulse": curvePulse,
                                   "rise": curveRise,
                                   "fall": curveFall,
                                   "cssEaseOut": curveCssEaseOut,
                                   "release": curveRelease,
                                   "snappy": curveSnappy
                                 })

  // Semantic motion tokens (DESIGN §1.7 table). Durations only; the curve
  // and transform for each are in the table and in the shared primitives.
  readonly property int motionPointer: _motion(150)      // swift, hover colour
  readonly property int motionPress: durFast             // cssEaseOut, scale to pressScale
  readonly property int motionRelease: durSlow           // release, back to 1
  readonly property int motionFocus: durFast             // cssEaseOut, focus ring
  readonly property int motionPopupIn: durSheet          // snappy
  readonly property int motionPopupOut: durSnap          // cssEaseOut
  readonly property int motionDialogIn: durBase          // out
  readonly property int motionDialogOut: _motion(150)    // out
  readonly property int motionScrim: _motion(150)        // cssEaseOut
  readonly property int motionEnter: _motion(300, 150)   // out
  readonly property int motionExit: _motion(200, 120)    // out
  readonly property int motionPanel: _motion(300, 150)   // out
  readonly property int motionExpand: durBase            // expand
  readonly property int motionPage: durSheet             // out
  readonly property int motionBubbleIn: durSheet         // enter
  readonly property int motionBubbleOut: _motion(180)    // fall
  readonly property int motionOsdIn: durSheet            // enter
  readonly property int motionOsdOut: _motion(180)       // fall
  readonly property int motionSwitch: durBase            // overshoot (knob) / swift (colour)
  readonly property int motionSnap: durSnap              // snap
  readonly property int motionSnapBack: durSheet         // snappy, drag released short of its threshold
  readonly property int motionNavZoom: durBase           // overshoot
  readonly property int motionTheme: durSlow             // swift
  readonly property int motionScrollWheel: _motion(800)  // swift
  readonly property int motionProgramScroll: durSheet    // out
  // gxde-dock appswingeffectbuilder.h:87-118 — attention swing cycle (Linear keyframes)
  readonly property int motionSwing: _motion(1200)
  // Half-period of decorative pulses (pulse curve), e.g. a drop-target glow
  readonly property int motionPulse: durSlow
  // Half-period of a slow ambient breath (open-claude-ui cds-theme.css:513,
  // the 3 s clay breathe), e.g. the setup wizard's logo
  readonly property int motionBreathe: _motion(1500)
  // Busy spinner revolution (a loop period, not a transition)
  readonly property int spinPeriod: 1000
  // Clock period driving ambient shader effects (weather card): a time base
  // for the shader, not a motion; it stops under reduceMotion.
  readonly property int ambientShaderPeriod: 300000
  // Per-row cascade delay between siblings entering/leaving in the same sync
  // (DESIGN §1.7). A delay, not a curve: single-item changes stay instant.
  readonly property int motionStagger: _motion(30)
  readonly property int motionStaggerCap: 8

  // Transform amounts paired with the tokens above (unscaled px, like the
  // popupArrow*/popupGap geometry). ClaudeMotionPresets.ts:172-205,
  // ConfirmationDialog.tsx:87-90, cds-theme.css:483-484,614-631.
  readonly property real pressScale: 0.975
  readonly property real popupEnterScale: 0.95
  readonly property real popupExitScale: 0.96
  readonly property int popupEnterOffset: 4
  readonly property int popupExitOffset: 2
  readonly property real dialogEnterScale: 0.95
  readonly property real bubbleEnterScale: 0.96
  readonly property int bubbleSlide: 12
  readonly property int osdEnterOffset: 12
  readonly property int osdExitOffset: 8
  // App-strip enter/exit recipe (DESIGN §1.7): the icon shrinks to this and
  // slides this far toward the screen edge as its slot collapses.
  readonly property real stripExitScale: 0.5
  readonly property int stripEdgeSlide: 8
  // Scroll edge fade zone (DESIGN §1.11, cds-theme.css:196)
  readonly property int scrollFadeSize: 28

  // Shared widget metrics (Widgets/*) — fallback implicit sizes so a bare
  // scrollable view still lays out, the scrollbar handle's minimum extent,
  // the marquee gap between a scrolling text's two copies, the icon-picker
  // preview glyph, and the file-picker dialog's own metrics.
  readonly property int viewImplicitSize: 200
  readonly property int scrollbarHandleMinSize: 100
  readonly property int scrollTextGap: 50
  readonly property int iconPickerPreviewSize: 42
  readonly property int filePickerWidth: 900
  readonly property int filePickerHeight: 700
  readonly property int filePickerToolbarHeight: 45
  readonly property int filePickerListRowHeight: 40
  readonly property int filePickerThumbSize: 120
  readonly property int busyIndicatorSize: 20
  // Accent circle with a check glyph marking a selected item (setup wizard
  // wallpaper strip, file-picker thumbnails).
  readonly property int checkBadgeSize: 24
  // Notification settings preview (widgets preview the clock text on a
  // bordered card) and the date-format token picker in clock settings.
  readonly property int clockPreviewWidth: 320
  readonly property int clockPreviewHeight: 160
  readonly property int dateTokenPickerHeight: 300
  readonly property int dateTokenPickerHeightCompact: 200
  readonly property int dateTokenChipHeight: 22
  readonly property int dateTokenCategoryWidth: 70
  readonly property int dateTokenChipWidth: 100
  readonly property int dateTokenExampleWidth: 90
  // Card-level one-offs: the month-grid event dots and the elided city-name
  // cap in the weather header.
  readonly property int calendarEventDotSize: 4
  readonly property int weatherCityNameMaxWidth: 150

  // Text caret blink half-period (ms): a convention of text fields, not a
  // motion; it is not stretched by animationSpeed. Smooth blinking stops
  // under reduceMotion (a plain on/off toggle takes over).
  readonly property int caretBlinkMs: 530

  // Timeouts (ms) — OSD auto-hide lives in Settings.data.osd.autoHideMs and
  // notification duration in Settings.data.notifications.*, both user-facing.
  readonly property int tooltipDelayDock: 500

  // DDE type scale (points, same unit as the other fontSize* tokens)
  readonly property real fontSizeBody: 9
  readonly property real fontSizeTitle: 10.5
  readonly property real fontSizeSubtitle: 12
  readonly property real fontSizeClockCC: 34.5
  readonly property real fontSizeLockClock: 51
  // Lock-screen 16 px labels: user name under the avatar and the date under
  // the clock (§3.9)
  readonly property real fontSizeLockLabel: 16

  // ----------------------------------------------------------------
  // §3.6 notification bubble / toast (gxde-session-ui bubble.h: Padding=20,
  // BubbleWidth=300, BubbleHeight=70; appicon 48 at (11,11); body at x=70,
  // width 220 (150 when actions exist); ActionButton 70 wide)
  // ----------------------------------------------------------------
  readonly property int bubbleBaseWidth: 300
  readonly property int bubbleBaseHeight: 72
  readonly property int bubbleEdgeOffset: 20
  readonly property int bubbleStackSpacing: 12
  readonly property int bubbleIconSize: 48
  readonly property int bubbleIconInset: 12
  readonly property int bubbleTextInset: 72
  readonly property int bubbleTextWidth: 220
  readonly property int bubbleTextWidthWithActions: 150
  readonly property int bubbleActionsWidth: 70
  readonly property int bubbleMaxBodyLines: 3
  // Compact action button inside a toast (§3.6)
  readonly property int toastActionHeight: 24
  // Notification centre list: the small "Notifications"/"clear" header row
  // and the stacked-card slivers peeking under a collapsed group.
  readonly property int notifListHeaderHeight: 24
  readonly property int notifStackPeekHeight: 4

  // ----------------------------------------------------------------
  // §3.7 OSD tile (dde-osd/container.cpp: contentSize 140x140,
  // moveToCenter keeps the tile 180 px above the screen bottom)
  // ----------------------------------------------------------------
  readonly property int osdTileSize: 140
  readonly property int osdBottomOffset: 180
  // DDE draws its OSD SVGs at their natural 64 px size (icons/OSD_*.svg,
  // common.cpp DrawImage); a 48 pt symbolic glyph inks ≈52 px, keeping the
  // same share of the 140 px tile.
  readonly property int osdIconSize: 48
  // Panel empty-state glyph (wifi-off, lock, package…): same 48 pt ink as
  // the bubble/OSD icon family.
  readonly property int emptyStateIconSize: 48
  readonly property int osdIconOffset: 40 // icon only
  readonly property int osdIconOffsetWithText: 24
  readonly property int osdIconOffsetWithProgress: 32
  readonly property int osdProgressWidth: 80
  readonly property int osdProgressHeight: 4
  readonly property int osdProgressOffset: 112
  readonly property int osdOverdriveMax: 150 // percent
  readonly property int osdTickWidth: 1
  readonly property int osdTickHeight: 5

  // ----------------------------------------------------------------
  // §3.8 shutdown row (rounditembutton.cpp: 140x140, icon 75, spacing 10,
  // checked = black @0.41 rounded 10)
  // ----------------------------------------------------------------
  readonly property int shutdownButtonSize: 140
  readonly property int shutdownButtonIcon: 75
  readonly property int shutdownButtonSpacing: 12
  readonly property int shutdownCountdownOffset: 40
  // rounditembutton.cpp:104-111 — leading spacing before the 75x75 icon, the
  // wrapping label sits right under it
  readonly property int shutdownButtonIconTextGap: 12

  // ----------------------------------------------------------------
  // §3.9 lock screen (sessionbasewindow.cpp: bottom widget 132 tall;
  // constants.h: PASSWDLINEEIDT_WIDTH=280, PASSWDLINEEDIT_HEIGHT=36;
  // useravatar LARGE = 100; controlwidget spacing 26 / trailing 60)
  // ----------------------------------------------------------------
  readonly property int lockBandHeight: 132
  readonly property int lockBandMargin: 32
  readonly property int lockClockInset: 48
  readonly property int lockControlSpacing: 24
  readonly property int lockControlTrailing: 60
  // Info/countdown message pill over the bottom band and its offset from the
  // screen bottom (port values — both sit above the password area).
  readonly property int lockMessageHeight: 50
  readonly property int lockMessageBottomGap: Math.round(360 * uiScaleRatio)
  readonly property int lockAvatarSize: 100
  readonly property int lockNameGap: 24
  readonly property int lockPasswordWidth: 280
  readonly property int lockPasswordHeight: 36
  readonly property int lockPasswordGap: 20
  // DESIGN §3.9: the field shares radiusItem (6 px), not a pill
  readonly property int lockPasswordFieldRadius: radiusItem
  // Field internals — port geometry, no DDE source: the caret, password
  // dots and spinner share the field's content line height; the embedded
  // unlock button is a 28 px hit area holding the 18 px unlock_* artwork.
  readonly property int lockPanelMargin: 16
  readonly property int lockFieldContentHeight: 20
  readonly property int lockCaretWidth: 2
  readonly property int lockUnlockButtonSize: 28
  readonly property int lockUnlockIconSize: 18

  // Control center home (DESIGN §3.5.1–3.5.2)
  // 408 px frame, flush right edge, full screen height (gxde-control-center frame.h:53)
  readonly property int controlCenterWidth: Math.round(408 * uiScaleRatio)
  readonly property int controlCenterHeaderHeight: Math.round(140 * uiScaleRatio)
  readonly property int controlCenterHeaderMarginLeft: Math.round(40 * uiScaleRatio)
  readonly property int controlCenterHeaderMarginTop: Math.round(12 * uiScaleRatio)
  // Header column spacing + avatar (gxde-control-center mainwidget.cpp:140,
  // avatarwidget.h:34)
  readonly property int controlCenterHeaderSpacing: Math.round(32 * uiScaleRatio)
  readonly property int controlCenterAvatarSize: Math.round(60 * uiScaleRatio)
  // Trailing space after the header's right-side buttons (mainwidget.cpp:146)
  readonly property int controlCenterHeaderMarginRight: Math.round(20 * uiScaleRatio)
  // Notification-toggle bell in the header — 32 px render of the 64 px
  // notifications_toggle_*.svg artwork (sourceSize = 2x for sharpness).
  readonly property int controlCenterBellIconSize: 32
  // Module grid cell inset (navdelegate.cpp:41-57) and icon 24 px
  readonly property int moduleCellInset: Math.round(4 * uiScaleRatio)
  readonly property int moduleCellIcon: Math.round(24 * uiScaleRatio)
  // QuickSwitchButton: 70x72, glyph 24 px bottom-aligned 32 px above the
  // bottom, one-line name 12 px above the bottom (DESIGN §3.5.2). The cell
  // grew from DDE's 70x60 icon-only box (quickswitchbutton.cpp:41-46) so the
  // name is readable without hovering; on-state block keeps radiusPopup +
  // 4 px bottom margin.
  readonly property int quickSwitchWidth: Math.round(70 * uiScaleRatio)
  readonly property int quickSwitchHeight: Math.round(72 * uiScaleRatio)
  readonly property int quickSwitchIconSize: Math.round(24 * uiScaleRatio)
  readonly property int quickSwitchIconBottomMargin: Math.round(32 * uiScaleRatio)
  readonly property int quickSwitchLabelBottomMargin: Math.round(12 * uiScaleRatio)
  readonly property int quickSwitchLabelSideMargin: Math.round(4 * uiScaleRatio)
  // Basic page slider track height (4 px grid)
  readonly property int sliderBasicHeight: Math.round(36 * uiScaleRatio * Settings.data.ui.rowHeightScale)
  // Quick-control page slot height for the fixed-height pages (basic page:
  // two sliderBasicHeight rows + two switch rows, 5×2 = 10 cells cap; detail
  // pages scroll inside it): inner gaps (2×S spacing + 2×S row top margins +
  // S row spacing) + outer margins (2×M). Page 0 (cards) sizes itself to its
  // own content instead, and each page's preferred height drives the strip —
  // the panel shrinks/grows to the current page so no page leaves dead
  // space (〔演进〕: was a shared fixed slot sized by the tallest page).
  readonly property int controlCenterMediaCardRowHeight: Math.round(160 * uiScaleRatio)
  readonly property int quickControlPanelHeight: sliderBasicHeight * 2 + quickSwitchHeight * 2 + marginS * 5 + marginM * 2
  readonly property int quickSwitchBlockBottomMargin: Math.round(4 * uiScaleRatio)
  // Page indicator: height 40, dot alphas from DESIGN §3.5.2
  readonly property int pageIndicatorHeight: Math.round(40 * uiScaleRatio)
  readonly property int pageDotSize: 8
  readonly property real pageDotCurrent: 0.8
  readonly property real pageDotOther: 0.3
  // Wheel page switching is debounced by 200 ms (indicatorwidget.cpp:72-74)
  readonly property int pageSwitchDebounce: 200
  // Detail list rows are 36 px tall (wifilistmodel.cpp:95)
  // Row-family heights ride ui.rowHeightScale (0.9-1.2, DESIGN §3.5.4)
  readonly property int detailRowHeight: Math.round(36 * uiScaleRatio * Settings.data.ui.rowHeightScale)
  // Quick-panel (dock popup) rows share the 36 px grid of §3.5.2 lists but
  // are a separate family from the settings detailRowHeight.
  readonly property int quickPanelRowHeight: Math.round(36 * uiScaleRatio * Settings.data.ui.rowHeightScale)
  // Sub-rows inside quick panels — port values, no DDE source: the thin
  // NValueSlider strips, the single-line compact rows (battery profile,
  // player selector, stat lines), the 2 px gauge/progress tracks, the
  // fixed-width percent readout, the media track art, and the spectrum strip.
  readonly property int quickPanelSliderHeight: 22
  readonly property int quickPanelCompactRowHeight: 28
  readonly property int progressTrackHeight: 2
  readonly property int percentReadoutWidth: 40
  readonly property int mediaPanelArtSize: 64
  readonly property int spectrumStripHeight: 20

  // Settings pages inside the control center (DESIGN §3.5.3–3.5.4)
  // 56 px icon rail, spacing 20; content 352 (frame mode) / 640 (window mode)
  readonly property int settingsRailWidth: Math.round(56 * uiScaleRatio)
  readonly property int settingsRailSpacing: Math.round(20 * uiScaleRatio)
  readonly property int settingsModuleContentWidth: Math.round(352 * uiScaleRatio)
  readonly property int settingsWindowContentWidth: Math.round(640 * uiScaleRatio)
  // All-settings page (DESIGN §3.5.3): nav→content scroll (motionSettingsScroll,
  // swift — CDS caps long jumps at durSlow); module headers; lazy tab placeholders.
  readonly property int motionSettingsScroll: durSlow
  readonly property int settingsModuleHeadLeft: Math.round(12 * uiScaleRatio)
  readonly property int settingsModuleHeadIcon: Math.round(24 * uiScaleRatio)
  readonly property int settingsModuleHeadPadV: Math.round(4 * uiScaleRatio)
  readonly property int settingsRailButtonMarginH: Math.round(8 * uiScaleRatio)
  readonly property int settingsRailButtonPadV: Math.round(4 * uiScaleRatio)
  // Unselected rail glyph alpha: nav_<module>_normal.svg ships its dim in the
  // artwork itself (group fill-opacity 0.2); the checked nav_<module>.svg is
  // full-white (navigationbar.cpp:119-120, gxde-control-center).
  readonly property real settingsRailIconDim: 0.2
  readonly property int settingsTabEstimateHeight: Math.round(480 * uiScaleRatio)
  // Content column insets (DESIGN §3.5.3, 4 px grid):
  // rows, separator and search field stop 8 px short of the frame edge;
  // separator lands 16 px under the centered title.
  readonly property int settingsContentInset: Math.round(8 * uiScaleRatio)
  readonly property int settingsModuleSeparatorGap: Math.round(16 * uiScaleRatio)
  // Module stack geometry inside the settings scroll (Gestalt L5/L2, §1.12):
  // 32 px between module sections, 8 px above the first, 24 px after the last;
  // module head sits 12 px above its first group (12 < 16 binds head to its own group).
  readonly property int settingsModuleSpacing: Math.round(32 * uiScaleRatio)
  readonly property int settingsModuleTopInset: Math.round(8 * uiScaleRatio)
  readonly property int settingsModuleBottomInset: Math.round(24 * uiScaleRatio)
  readonly property int settingsModuleHeadSpacing: Math.round(12 * uiScaleRatio)
  // SettingsGroup: 1 px row gap, outer corners radiusItem; the head is a 24 px
  // row INSIDE the block.
  readonly property int settingsGroupGap: Math.round(1 * uiScaleRatio)
  readonly property int settingsHeadHeight: Math.round(24 * uiScaleRatio)
  // SettingsHead insets its title 16 px from the left and 12 px from the right.
  readonly property int settingsHeadPaddingH: Math.round(16 * uiScaleRatio)
  readonly property int settingsHeadPaddingRight: Math.round(12 * uiScaleRatio)
  // Group-head title weight: NormalLabel at font-weight 550
  // (#SettingsHeadTitle / #SettingsHeaderItemTitle, common.qss:33-38).
  readonly property int settingsHeadTitleWeight: 550
  // SettingsItem (DESIGN §3.5.4): row 36, padding (16, 8)
  readonly property int settingsRowHeight: detailRowHeight
  readonly property int settingsRowPaddingH: Math.round(16 * uiScaleRatio)
  readonly property int settingsRowPaddingV: Math.round(8 * uiScaleRatio)
  // DSwitchButton: 40x20 capsule, 16 px knob, 2 px inset (fits 36 px row height)
  readonly property int switchWidth: Math.round(40 * uiScaleRatio)
  readonly property int switchHeight: Math.round(20 * uiScaleRatio)
  readonly property int switchKnob: Math.round(16 * uiScaleRatio)
  readonly property int switchKnobInset: Math.round(2 * uiScaleRatio)
  // Text fields (LineEditWidget / ComboBoxWidget / spin box): 32 high, radiusItem (6)
  readonly property int settingsFieldHeight: Math.round(32 * uiScaleRatio * Settings.data.ui.rowHeightScale)
  readonly property int settingsFieldRadius: radiusItem
  // LineEditWidget fixes its title column at 140 px (lineeditwidget.cpp:83) and
  // leaves the spacing at 0 — the visible gap comes from the column, which only
  // holds a short title in DDE. Our label column also wraps the description, so
  // it is always full and the label→control gap must be marginM like every
  // other dcc row (NDccRow).
  readonly property int settingsFieldTitleWidth: Math.round(140 * uiScaleRatio)
  // The DDE 140 px title floor does not fit a settings row:
  // 140 + marginL + settingsFieldWidth is wider than
  // settingsRowContentMaxWidth, so a long title pushed the control out of
  // the row and off the panel edge. This cap is the most the title may
  // demand; the label wraps inside it and the control stays
  // settingsFieldWidth (DESIGN §3.5.4). marginL is the wider title→control
  // gap, so a marginM row still fits.
  readonly property int settingsFieldTitleMaxWidth: Math.max(0, settingsRowContentMaxWidth - marginL - settingsFieldWidth)
  // Control column width (DESIGN §3.5.4 控件列宽, 4 px grid): dropdowns,
  // searchable dropdowns, spin boxes and single-line inputs in a settings row
  // are all 168 px wide (42 * 4).
  readonly property real settingsFieldWidth: Math.round(168 * uiScaleRatio)
  // Hand-rolled brightness row (BrightnessSubTab, no DDE counterpart): label
  // column + percent readout. Local alignment constants, kept separate from
  // the DCC LineEdit title column above; previously unscaled literals.
  readonly property int settingsBrightnessLabelWidth: Math.round(90 * uiScaleRatio)
  readonly property int settingsBrightnessValueWidth: Math.round(55 * uiScaleRatio)
  // Sunrise/sunset group gap + selected-scheme check badge (ColorsSubTab):
  // one-off 20 px constants, scaled like everything else.
  readonly property int settingsTimeGroupGap: Math.round(20 * uiScaleRatio)
  readonly property int settingsSchemeBadgeSize: Math.round(20 * uiScaleRatio)
  // NextPageWidget: 4 px between value and chevron, 16 px chevron
  readonly property int settingsNextGap: Math.round(4 * uiScaleRatio)
  readonly property int settingsNextChevronSize: Math.round(16 * uiScaleRatio)
  // Spacing between two SettingsGroups (Gestalt L3: 16 px > 12 px moduleHeadSpacing).
  readonly property int settingsGroupSpacing: Math.round(16 * uiScaleRatio)
  // Usable width inside a settings row: 352 module content - 8 content inset - 2*16 row padding = 312 (4 px grid).
  readonly property int settingsRowContentMaxWidth: Math.round(312 * uiScaleRatio)
  // DCCSlider row: the groove sits under the title, 8 px of breathing room (4 px grid).
  readonly property int settingsSliderTitleGap: Math.round(8 * uiScaleRatio)

  // Widget-settings popups (bar/CC/desktop-widget settings dialogs — port
  // UI, not dcc rows): content column width, the wider control column than
  // settingsFieldWidth their popups use, the scroll area's floor, embedded
  // list boxes, narrow numeric inputs, and the small in-popup dialogs.
  readonly property int settingsWidgetContentWidth: 700
  readonly property int settingsPopupFieldWidth: 200
  readonly property int settingsPopupFieldWidthWide: 300
  readonly property int settingsScrollMinHeight: 100
  readonly property int settingsListHeight: 150
  readonly property int settingsListRowHeight: 40
  readonly property int settingsNumericFieldWidth: 80
  readonly property int settingsPopupWidth: 500
  readonly property int schemeDownloaderListHeight: 400

  // ----------------------------------------------------------------
  // §3.4.1 fullscreen launcher (gxde-launcher fullscreenframe.cpp:1319-1341,
  // searchwidget.cpp:81-103, calculate_util.cpp:47-54,104-145, constants.h)
  // ----------------------------------------------------------------
  // Search row: 30 px band, left/right margins 30, 30 px between the right-hand
  // buttons (searchwidget.cpp:82-102); top band 30, + dock height when the taskbar
  // sits on top (fullscreenframe.cpp:1321-1334)
  readonly property int launcherTopBand: 32
  readonly property int launcherSearchWidth: 290
  readonly property int launcherSearchHeight: 32
  // Search field inner insets — 4 px grid.
  readonly property int launcherSearchInsetLeft: 24
  readonly property int launcherSearchInsetRight: 16
  // Clipboard preview card to the right of the results list (port value).
  readonly property int launcherClipboardPreviewWidth: 260
  readonly property int launcherSearchButtonSize: 22 // category / unfullscreen
  readonly property int launcherSearchButtonSizeAlt: 24 // settings
  readonly property int launcherSearchButtonGap: 32
  readonly property int launcherAppsAreaTopMargin: 20 // APPS_AREA_TOP_MARGIN
  // calculateBesidePadding(): 180 px, 130 px when the screen is <= 1366 wide
  readonly property int launcherSidePaddingWide: 180
  readonly property int launcherSidePaddingNarrow: 130
  readonly property int launcherSidePaddingBreakpoint: 1366
  // calculateAppLayout(): cell budget 170/200 and spacing 12/16 at the 1440 breakpoint
  readonly property int launcherCellBudgetWide: 200
  readonly property int launcherCellBudgetNarrow: 170
  readonly property int launcherCellBudgetBreakpoint: 1440
  readonly property int launcherCellSpacingWide: 16
  readonly property int launcherCellSpacingNarrow: 12
  readonly property int launcherGridBottomMargin: 60 // VIEWLIST_BOTTOM_MARGIN
  readonly property int launcherGradientBand: 60 // §1.8 fade band

  // Category navigation (navigationwidget.cpp, categorybutton.cpp, constants.h)
  readonly property int launcherCategoryIconSize: 22 // *_22px.svg
  readonly property int launcherCategoryRowHeight: Math.round(42 * Settings.data.ui.rowHeightScale) // NAVIGATION_ICON_HEIGHT 50/1.2
  readonly property int launcherCategoryTitleHeight: 50 // CATEGORY_TITLE_WIDGET_HEIGHT
  readonly property real launcherNavZoom: 1.2 // enterEvent zoom level

  // ----------------------------------------------------------------
  // §3.4.2 mini launcher (windowedframe.cpp:158-171, miniframerightbar.cpp:144,
  // avatar.cpp:42, datetimewidget.cpp:35, miniframebutton.cpp:43-48)
  // ----------------------------------------------------------------
  readonly property int launcherMiniHeight: 502
  readonly property int launcherMiniLeftPaneWidth: 320
  readonly property int launcherMiniRightPaneWidth: 160
  readonly property int launcherMiniDockGap: 1 // adjustPosition(): +1 px off the taskbar
  readonly property int launcherMiniRowHeight: Math.round(36 * Settings.data.ui.rowHeightScale) // app rows and the switch button
  readonly property int launcherMiniAvatarSize: 60 // avatar.cpp:42
  readonly property int launcherMiniTopBand: 32 // right bar top spacing
  readonly property int launcherMiniModeToggleSize: 24 // fullscreen_normal.png
  readonly property int launcherMiniEnterIconSize: 20 // enter_details_normal.svg
  // New-app accent dot on the grid label (appitemdelegate.cpp:172).
  readonly property int launcherNewDotSize: 8
  readonly property int launcherMiniPaddingLeft: 16
  readonly property int launcherMiniPaddingRight: 12
  readonly property int launcherMiniPaddingBottom: 16
  // Left pane bottom band
  readonly property int launcherMiniBottomGap: 16
  // MiniFrameButton::updateFont(): max(base px + 2, 14). 14 px at 96 dpi == 10.5 pt
  readonly property real launcherMiniButtonFontSize: 10.5
  // Row pitch for the six place rows
  readonly property int launcherMiniButtonRowHeight: 32
  // DatetimeWidget: 40 px clock, then the long-format date in onShellTertiary
  readonly property real launcherMiniClockSize: 40
  readonly property int launcherMiniPlaceIconSize: 22

  // Dock icon size presets
  readonly property int dockIconSmall: 30
  readonly property int dockIconMedium: 36
  readonly property int dockIconLarge: 48

  // DDE fashion dock item metrics (gxde-dock appitem.cpp: thickness = iconSize*1.5,
  // length = thickness*1.1, icon = 0.8*min(w,h))
  readonly property int dockItemThickness: Math.round(Settings.data.dock.iconSize * 1.5)
  readonly property int dockItemLength: Math.round(dockItemThickness * 1.1)
  readonly property int dockIconContent: Math.round(Math.min(dockItemThickness, dockItemLength) * 0.8)

  // DDE plugin-item sizeHint (DESIGN §3.1.4; gxde-dock plugin widgets all
  // report 26x26, e.g. plugins/shutdown/pluginwidget.cpp:35)
  readonly property int dockPluginSize: 26

  // Running/hover pill under taskbar, tray and workspace icons. DDE draws a
  // 20x2 bar (appitem.cpp:320-358); the port keeps the thicker pill shape —
  // one token so the three copies cannot drift.
  readonly property int dockIndicatorHeight: 4
  // Fashion-mode icon flow spacing — port geometry (gxde-dock packs items at
  // setSpacing(0) and bakes air into each item instead).
  readonly property int dockFashionSpacing: 8
  // Unread-count dot on the bar notification bell.
  readonly property int notificationBadgeSize: 8

  // Fashion-mode plugin cell metrics. dock.pluginSpacing is the air on each
  // side of the tile — the cell grows from the tile instead of consuming a
  // full itemThickness slot (which read as oversized gaps between plugins).
  readonly property real dockPluginTileSize: Math.round(dockItemThickness * 0.66)
  readonly property real dockPluginCellSize: dockPluginTileSize + Settings.data.dock.pluginSpacing * 2

  // DDE fashion clock face geometry, verbatim from
  // gxde-dock/plugins/datetime/datetimewidget.cpp:123-186. Every step there is
  // integer arithmetic on int, so the ratios are truncated the same way here.
  readonly property real dockClockFaceRatio: 0.8 // perfectIconSize = min(w, h) * 0.8
  readonly property real dockClockBigNumHeightRatio: 0.4 // bigNumHeight = perfectIconSize / 2.5
  readonly property real dockClockBigNumWidthRatio: 4 / 9 // bigNumWidth = bigNumHeight * 8 / 18
  readonly property real dockClockSmallNumHeightRatio: 0.5 // smallNumHeight = bigNumHeight / 2
  readonly property real dockClockSmallNumWidthRatio: 5 / 9 // smallNumWidth = smallNumHeight * 5 / 9
  readonly property int dockClockBigNumGap: 1 // between the two big digits (line 146)
  readonly property int dockClockSmallNumGap: 1 // between the two small digits (line 160, 185)
  readonly property int dockClockBigSmallGap: 2 // big block to small block / am-pm tips (line 154, 173, 179)
  readonly property int dockClockBigNumLeftBias: 1 // "… - bigNumWidth * 2 + 1" (line 140)
  readonly property int dockClockAmPmLeftInset: 1 // 12h branch drops the small digits by 1 px (line 154)

  // ---- Wallpaper selection filmstrip (DESIGN §3.10) ----
  // Derived from dde-desktop; references/ has no counterpart, so the numbers
  // come from DESIGN.md §3.10 only.
  readonly property int wallpaperStripThumbWidth: Math.round(160 * uiScaleRatio)
  readonly property int wallpaperStripThumbHeight: Math.round(wallpaperStripThumbWidth * 9 / 16)
  readonly property int wallpaperStripSpacing: Math.round(12 * uiScaleRatio)
  readonly property int wallpaperStripRowHeight: Math.round(32 * Settings.data.ui.rowHeightScale) // §3.5.4 field height
  readonly property int wallpaperStripActionHeight: 28 // capsule button row under a hovered thumb
  // ~160 at uiScaleRatio 1: 90 thumb + 30 source row + 26 actions + 2 x marginS
  readonly property int wallpaperStripHeight: wallpaperStripThumbHeight + wallpaperStripRowHeight + wallpaperStripActionHeight + marginS * 2
  readonly property int wallpaperStripCurrentRingWidth: 2 // §3.10 accent ring on the current wallpaper
}
